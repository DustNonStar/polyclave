//! Host-owned Git state and run orchestration.
pub mod classify;
pub mod mirror;
pub mod old_test_rerun;
pub mod recovery;
pub mod runner;
pub mod runs;
pub mod scope;
mod stage;
pub mod stall;
pub mod worktree;

#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("invalid host Git state: {0}")]
    Invalid(&'static str),
    #[error("host Git I/O failed")]
    Io(#[from] std::io::Error),
    #[error("Git operation failed: {0}")]
    Command(&'static str),
}

impl GitError {
    /// Returns `true` when the host could not confirm that a Git command's
    /// process tree stopped. Callers must quarantine the affected Attempt
    /// rather than treating this as an ordinary Git failure.
    pub fn is_stop_unconfirmed(&self) -> bool {
        matches!(self, Self::Io(err) if polyclave_os::is_stop_unconfirmed(err))
    }
}
