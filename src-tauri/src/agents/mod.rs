//! One module per coding agent. Each one translates its agent's hooks into
//! normalized events and knows how to register itself in the agent's config.

pub mod claude;

/// `pulse hook <agent> <event>`. Unknown agents are ignored silently, like any hook error.
pub fn hook(agent: &str, event: &str) {
    if agent == claude::AGENT {
        claude::hook(event);
    }
}

/// `pulse statusline <agent>`.
pub fn statusline(agent: &str) {
    if agent == claude::AGENT {
        claude::statusline();
    }
}
