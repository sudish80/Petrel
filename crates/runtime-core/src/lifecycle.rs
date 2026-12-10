//! Application lifecycle state machine.

use serde::{Deserialize, Serialize};

/// Lifecycle states of a Petrel application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LifecycleState {
    Starting,
    Running,
    Suspended,
    Stopping,
    Stopped,
}

impl LifecycleState {
    /// Whether the application is in a state that accepts user interaction.
    pub fn is_active(&self) -> bool {
        matches!(self, LifecycleState::Running)
    }

    /// Whether transitions out of this state are permitted.
    pub fn can_transition(&self, next: LifecycleState) -> bool {
        use LifecycleState::*;
        matches!(
            (self, next),
            (Starting, Running)
                | (Starting, Stopping)
                | (Running, Suspended)
                | (Running, Stopping)
                | (Suspended, Running)
                | (Suspended, Stopping)
                | (Stopping, Stopped)
        )
    }
}

/// Events emitted as the application moves between lifecycle states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LifecycleEvent {
    Initialized,
    Started,
    Suspended,
    Resumed,
    Shutdown,
}

impl LifecycleEvent {
    pub fn state(&self) -> LifecycleState {
        match self {
            LifecycleEvent::Initialized => LifecycleState::Starting,
            LifecycleEvent::Started => LifecycleState::Running,
            LifecycleEvent::Suspended => LifecycleState::Suspended,
            LifecycleEvent::Resumed => LifecycleState::Running,
            LifecycleEvent::Shutdown => LifecycleState::Stopped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_are_validated() {
        assert!(LifecycleState::Starting.can_transition(LifecycleState::Running));
        assert!(!LifecycleState::Stopped.can_transition(LifecycleState::Running));
        assert!(LifecycleState::Running.can_transition(LifecycleState::Suspended));
        assert!(LifecycleState::Suspended.can_transition(LifecycleEvent::Resumed.state()));
    }
}
