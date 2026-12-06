//! # git-same — CLI + TUI
//!
//! Library scaffolding for the `git-same` binary plus the release-tools
//! helpers `gen-completions` and `gen-manpage`. Implementation detail of
//! the binary; engine logic lives in `git-same-core`.

pub mod app;
pub mod banner;
pub mod cli;
pub mod commands;
#[cfg(feature = "tui")]
pub mod setup;
#[cfg(test)]
pub(crate) mod test_support {
    /// Serializes tests that change process-wide environment variables.
    pub static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Points `GIT_SAME_CONFIG_DIR` at a folder until dropped, holding
    /// [`ENV_LOCK`] for that time. A redirected config keeps a test away from
    /// the real user's config and control lock; the config lock it takes is
    /// `<dir>/config.lock`. Keep it alive until every background write a test
    /// started has answered: those resolve the config path when they run.
    pub(crate) struct RedirectedConfig {
        original: Option<std::ffi::OsString>,
        _env: tokio::sync::MutexGuard<'static, ()>,
    }

    impl RedirectedConfig {
        /// For `#[tokio::test]`s.
        pub(crate) async fn to(dir: &std::path::Path) -> Self {
            Self::redirect(ENV_LOCK.lock().await, dir)
        }

        /// For plain `#[test]`s (outside any runtime).
        pub(crate) fn blocking_to(dir: &std::path::Path) -> Self {
            Self::redirect(ENV_LOCK.blocking_lock(), dir)
        }

        fn redirect(env: tokio::sync::MutexGuard<'static, ()>, dir: &std::path::Path) -> Self {
            let original = std::env::var_os("GIT_SAME_CONFIG_DIR");
            std::env::set_var("GIT_SAME_CONFIG_DIR", dir);
            Self {
                original,
                _env: env,
            }
        }
    }

    impl Drop for RedirectedConfig {
        fn drop(&mut self) {
            match self.original.take() {
                Some(value) => std::env::set_var("GIT_SAME_CONFIG_DIR", value),
                None => std::env::remove_var("GIT_SAME_CONFIG_DIR"),
            }
        }
    }
}
#[cfg(feature = "tui")]
pub mod tui;
