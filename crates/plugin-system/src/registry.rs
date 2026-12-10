//! Plugin registry and lifecycle management.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::{Plugin, PluginContext, PluginError, PluginManifest, Result};

/// State of a plugin within the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginState {
    Registered,
    Initialized,
    Disabled,
    CleanedUp,
}

/// A registered plugin together with its runtime state.
pub struct RegisteredPlugin {
    plugin: Box<dyn Plugin>,
    pub state: PluginState,
}

/// The plugin registry.
///
/// Owns plugins, tracks lifecycle state, and validates declared
/// dependencies before initialization.
pub struct PluginRegistry {
    plugins: BTreeMap<String, RegisteredPlugin>,
    ctx: PluginContext,
}

impl PluginRegistry {
    pub fn new(ctx: PluginContext) -> Self {
        Self {
            plugins: BTreeMap::new(),
            ctx,
        }
    }

    /// Register a plugin. Dependencies are validated at initialization.
    pub fn register(&mut self, plugin: Box<dyn Plugin>) -> Result<()> {
        let name = plugin.name().to_string();
        if self.plugins.contains_key(&name) {
            return Err(PluginError::AlreadyRegistered(name));
        }
        self.plugins.insert(
            name,
            RegisteredPlugin {
                plugin,
                state: PluginState::Registered,
            },
        );
        Ok(())
    }

    /// Disable a plugin (kept registered but never initialized).
    pub fn disable(&mut self, name: &str) -> Result<()> {
        let entry = self
            .plugins
            .get_mut(name)
            .ok_or_else(|| PluginError::NotFound(name.into()))?;
        entry.state = PluginState::Disabled;
        Ok(())
    }

    pub fn is_loaded(&self, name: &str) -> bool {
        self.plugins
            .get(name)
            .is_some_and(|p| p.state == PluginState::Initialized)
    }

    /// Initialize all registered and enabled plugins in dependency order.
    pub fn initialize_all(&mut self) -> Result<()> {
        let names: Vec<String> = self.plugins.keys().cloned().collect();
        let order = self.dependency_order(&names)?;
        for name in order {
            if self
                .plugins
                .get(&name)
                .is_some_and(|p| p.state == PluginState::Disabled)
            {
                continue;
            }
            self.initialize_one(&name, std::collections::BTreeSet::new())?;
        }
        Ok(())
    }

    /// Initialize a single plugin after checking its dependencies.
    ///
    /// Disabled plugins are skipped consistently: initializing a plugin
    /// never initializes one of its disabled dependencies as a side effect.
    pub fn initialize_one(
        &mut self,
        name: &str,
        seen: std::collections::BTreeSet<String>,
    ) -> Result<()> {
        let mut seen = seen;
        if seen.contains(name) {
            return Err(PluginError::Init(name.into(), "dependency cycle".into()));
        }
        seen.insert(name.to_string());

        let deps: Vec<String> = {
            let plugin = self
                .plugins
                .get(name)
                .ok_or_else(|| PluginError::NotFound(name.into()))?;
            match plugin.state {
                // Already initialized, or deliberately disabled: nothing to do.
                PluginState::Initialized | PluginState::Disabled => return Ok(()),
                _ => {}
            }
            plugin
                .plugin
                .dependencies()
                .iter()
                .map(|s| s.to_string())
                .collect()
        };

        let mut missing = Vec::new();
        for dep in deps {
            let Some(dep_plugin) = self.plugins.get(&dep) else {
                missing.push(dep);
                continue;
            };
            // A disabled dependency must not be initialized as a side effect.
            if dep_plugin.state == PluginState::Disabled {
                continue;
            }
            self.initialize_one(&dep, seen.clone())?;
        }
        if !missing.is_empty() {
            return Err(PluginError::UnmetDependencies(name.into(), missing));
        }

        let plugin = self.plugins.get_mut(name).unwrap();
        plugin.plugin.initialize(&self.ctx)?;
        plugin.state = PluginState::Initialized;
        Ok(())
    }

    /// Collect all commands from initialized plugins.
    pub fn commands(&self) -> Vec<crate::PluginCommand> {
        self.plugins
            .values()
            .filter(|p| p.state == PluginState::Initialized)
            .flat_map(|p| p.plugin.commands())
            .collect()
    }

    /// Run cleanup on every initialized plugin.
    ///
    /// Each plugin is cleaned exactly once; already-cleaned plugins are
    /// never re-cleaned by later calls.
    pub fn cleanup_all(&mut self) {
        for plugin in self.plugins.values_mut() {
            if plugin.state == PluginState::Initialized {
                plugin.plugin.cleanup();
                plugin.state = PluginState::CleanedUp;
            }
        }
    }

    pub fn list(&self) -> Vec<(String, String, PluginState)> {
        self.plugins
            .iter()
            .map(|(name, p)| (name.clone(), p.plugin.version().to_string(), p.state))
            .collect()
    }

    /// Discover plugin manifests in a directory (for example a plugin cache).
    pub fn discover(dir: &Path) -> Result<Vec<PluginManifest>> {
        let mut manifests = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let manifest_path = entry.path().join("petrel-plugin.json");
            if manifest_path.exists() {
                let raw = std::fs::read_to_string(&manifest_path)?;
                let manifest: PluginManifest = serde_json::from_str(&raw)?;
                manifests.push(manifest);
            }
        }
        Ok(manifests)
    }

    fn dependency_order(&self, names: &[String]) -> Result<Vec<String>> {
        fn visit(
            name: &str,
            plugins: &BTreeMap<String, RegisteredPlugin>,
            visited: &mut std::collections::BTreeSet<String>,
            order: &mut Vec<String>,
        ) -> Result<()> {
            if visited.contains(name) {
                return Ok(());
            }
            visited.insert(name.to_string());
            // Missing dependencies are not pushed into the order:
            // `initialize_one` reports them as `UnmetDependencies`
            // on the plugin that declared them.
            if let Some(p) = plugins.get(name) {
                for dep in p.plugin.dependencies() {
                    visit(dep, plugins, visited, order)?;
                }
                order.push(name.to_string());
            }
            Ok(())
        }

        let mut visited = std::collections::BTreeSet::new();
        let mut order = Vec::new();
        for name in names {
            visit(name, &self.plugins, &mut visited, &mut order)?;
        }
        Ok(order)
    }
}

/// Helper for plugins that expose no commands and require no setup.
pub fn noop_commands() -> Vec<crate::PluginCommand> {
    Vec::new()
}

/// Convenience: register a plugin that serves a fixed JSON value.
pub fn static_value_plugin(
    name: &'static str,
    version: &'static str,
    value: Value,
) -> Box<dyn Plugin> {
    struct StaticValue {
        name: &'static str,
        version: &'static str,
        value: Value,
    }
    impl Plugin for StaticValue {
        fn name(&self) -> &str {
            self.name
        }
        fn version(&self) -> &str {
            self.version
        }
        fn commands(&self) -> Vec<crate::PluginCommand> {
            let value = self.value.clone();
            vec![crate::PluginCommand::new("get", move |_| Ok(value.clone()))]
        }
    }
    Box::new(StaticValue {
        name,
        version,
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn ctx() -> PluginContext {
        PluginContext {
            data_dir: PathBuf::from("/tmp"),
            config_dir: PathBuf::from("/tmp"),
            config: None,
        }
    }

    struct DemoPlugin {
        name: &'static str,
    }
    impl Plugin for DemoPlugin {
        fn name(&self) -> &str {
            self.name
        }
        fn version(&self) -> &str {
            "1.0.0"
        }
        fn commands(&self) -> Vec<crate::PluginCommand> {
            vec![crate::PluginCommand::new("ping", |_| {
                Ok(serde_json::json!("pong"))
            })]
        }
    }

    #[test]
    fn initializes_and_collects_commands() {
        let mut registry = PluginRegistry::new(ctx());
        registry
            .register(Box::new(DemoPlugin { name: "demo" }))
            .unwrap();
        registry.initialize_all().unwrap();
        assert!(registry.is_loaded("demo"));
        assert_eq!(registry.commands().len(), 1);
        registry.cleanup_all();
        assert_eq!(registry.list()[0].2, PluginState::CleanedUp);
    }

    #[test]
    fn missing_dependency_is_reported() {
        let mut registry = PluginRegistry::new(ctx());
        struct NeedsDep;
        impl Plugin for NeedsDep {
            fn name(&self) -> &str {
                "needs-dep"
            }
            fn version(&self) -> &str {
                "0.1.0"
            }
            fn dependencies(&self) -> &[&str] {
                &["does-not-exist"]
            }
        }
        registry.register(Box::new(NeedsDep)).unwrap();
        let err = registry.initialize_all().unwrap_err();
        assert!(
            matches!(&err, PluginError::UnmetDependencies(name, deps)
                if name == "needs-dep" && deps.as_slice() == ["does-not-exist"]),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn disabled_dependency_is_not_initialized() {
        let mut registry = PluginRegistry::new(ctx());

        struct Dep;
        impl Plugin for Dep {
            fn name(&self) -> &str {
                "dep"
            }
            fn version(&self) -> &str {
                "1.0.0"
            }
            fn commands(&self) -> Vec<crate::PluginCommand> {
                vec![crate::PluginCommand::new("dep-cmd", |_| {
                    Ok(serde_json::json!("dep"))
                })]
            }
        }
        struct UsesDep;
        impl Plugin for UsesDep {
            fn name(&self) -> &str {
                "uses-dep"
            }
            fn version(&self) -> &str {
                "1.0.0"
            }
            fn dependencies(&self) -> &[&str] {
                &["dep"]
            }
            fn commands(&self) -> Vec<crate::PluginCommand> {
                vec![crate::PluginCommand::new("uses-cmd", |_| {
                    Ok(serde_json::json!("uses"))
                })]
            }
        }

        registry.register(Box::new(Dep)).unwrap();
        registry.register(Box::new(UsesDep)).unwrap();
        registry.disable("dep").unwrap();

        // Initializing everything must succeed and skip the disabled dep.
        assert!(registry.initialize_all().is_ok());
        assert!(registry.is_loaded("uses-dep"));
        assert!(!registry.is_loaded("dep"));
        // Only the enabled plugin's commands are collected.
        assert_eq!(registry.commands().len(), 1);

        // Directly requesting the disabled plugin is also a no-op.
        assert!(registry
            .initialize_one("dep", std::collections::BTreeSet::new())
            .is_ok());
        assert!(!registry.is_loaded("dep"));
    }

    #[test]
    fn cleanup_runs_exactly_once_per_plugin() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;

        struct Counted {
            cleanups: Arc<AtomicU32>,
        }
        impl Plugin for Counted {
            fn name(&self) -> &str {
                "counted"
            }
            fn version(&self) -> &str {
                "1.0.0"
            }
            fn cleanup(&mut self) {
                self.cleanups.fetch_add(1, Ordering::SeqCst);
            }
        }

        let cleanups = Arc::new(AtomicU32::new(0));
        let mut registry = PluginRegistry::new(ctx());
        registry
            .register(Box::new(Counted {
                cleanups: cleanups.clone(),
            }))
            .unwrap();
        registry.initialize_all().unwrap();

        registry.cleanup_all();
        registry.cleanup_all();
        registry.cleanup_all();
        assert_eq!(cleanups.load(Ordering::SeqCst), 1);
        assert_eq!(registry.list()[0].2, PluginState::CleanedUp);
    }
}
