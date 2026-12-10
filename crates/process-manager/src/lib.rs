//! Permission-controlled subprocess management.
//!
//! Execution is only permitted when the supplied policy approves the
//! program; no background services are started by this module.

use std::collections::BTreeMap;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("execution of `{0}` is not permitted")]
    Denied(String),
    #[error("process not found: {0}")]
    NotFound(u64),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, ProcessError>;

/// A policy callback: `true` means the program may run.
pub type ExecutionPolicy = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// A managed subprocess registry.
pub struct ProcessManager {
    policy: ExecutionPolicy,
    children: BTreeMap<u64, Child>,
    next_id: AtomicU64,
}

impl ProcessManager {
    pub fn new(policy: ExecutionPolicy) -> Self {
        Self {
            policy,
            children: BTreeMap::new(),
            next_id: AtomicU64::new(1),
        }
    }

    fn authorize(&self, program: &str) -> Result<()> {
        if (self.policy)(program) {
            Ok(())
        } else {
            Err(ProcessError::Denied(program.into()))
        }
    }

    /// Spawn a child process with inherited I/O.
    pub fn spawn(&mut self, program: &str, args: &[String]) -> Result<u64> {
        self.authorize(program)?;
        let child = Command::new(program).args(args).spawn()?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.children.insert(id, child);
        Ok(id)
    }

    /// Run a program to completion and capture its output.
    pub fn output(&self, program: &str, args: &[String]) -> Result<Output> {
        self.authorize(program)?;
        Command::new(program)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(Into::into)
    }

    /// Try to terminate a managed child (idempotent).
    pub fn kill(&mut self, id: u64) -> Result<()> {
        let child = self
            .children
            .get_mut(&id)
            .ok_or(ProcessError::NotFound(id))?;
        match child.try_wait()? {
            Some(_) => Ok(()),
            None => child.kill().map_err(Into::into),
        }
    }

    /// Reap finished children (avoids zombies without a background task).
    pub fn reap(&mut self) -> Vec<u64> {
        let mut done = Vec::new();
        for (id, child) in &mut self.children {
            if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
                done.push(*id);
            }
        }
        for id in &done {
            self.children.remove(id);
        }
        done
    }

    pub fn managed_count(&self) -> usize {
        self.children.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_unapproved_programs() {
        let manager = ProcessManager::new(Box::new(|p| p == "allowed"));
        assert!(manager.output("denied", &[]).is_err());
    }

    #[test]
    fn captures_output_for_allowed_programs() {
        let manager = ProcessManager::new(Box::new(|_| true));
        let out = manager.output("echo", &["hello".into()]).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hello");
    }
}
