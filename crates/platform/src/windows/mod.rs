//! The Windows side. Plain decisions live in functions without Windows
//! calls, so that they are tested on the Mac; the calls are behind `cfg(windows)`.

pub mod extras;
pub mod formats;
pub mod front;
pub mod hotkey;
pub mod kalam;
pub mod keys;
pub mod overlay;
pub mod paste;
pub mod permissions;
pub mod pill;
pub mod scene;
pub mod sequence;
pub mod setup;
pub mod setup_layout;
pub mod tap;
pub mod tracker;
pub mod tree;

#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod draw;
#[cfg(windows)]
mod sys;

#[cfg(windows)]
pub use error::PlatformError;

#[cfg(windows)]
mod error {
    /// A Windows call that failed while setting something up. It names the call and the code, never a path or a
    /// name.
    #[derive(Debug, thiserror::Error)]
    #[error("{call} failed ({code:#010x})")]
    pub struct PlatformError {
        pub call: &'static str,
        pub code: i32,
    }

    impl PlatformError {
        pub(crate) fn new(call: &'static str, error: &::windows::core::Error) -> PlatformError {
            PlatformError {
                call,
                code: error.code().0,
            }
        }

        /// The failure of the call just made.
        pub(crate) fn last(call: &'static str) -> PlatformError {
            PlatformError::new(call, &::windows::core::Error::from_thread())
        }
    }

    impl From<::windows::core::Error> for PlatformError {
        fn from(error: ::windows::core::Error) -> PlatformError {
            PlatformError::new("a Windows call", &error)
        }
    }
}
