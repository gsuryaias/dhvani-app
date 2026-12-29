//! What the window in front allows: whether a release can be seen, whether keys can be sent to it. No Windows
//! calls.
//!
//! Windows keeps a program from reading keys of, or typing into, a program that is more privileged, and says
//! nothing when it refuses:
//! <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getasynckeystate> and
//! <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput>.

use super::sequence::Front;

/// The program behind a window, as far as we may look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Normal,
    /// Runs as administrator.
    Elevated,
    /// Windows would not let us ask, which only happens when it is more privileged than us.
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// One of Dhvani's own windows.
    pub ours: bool,
    pub owner: Owner,
}

/// Whether the window is closed to us: it belongs to a program more privileged than we are.
pub fn is_closed_to_us(we_are_elevated: bool, window: Option<Window>) -> bool {
    !we_are_elevated
        && window.is_some_and(|w| !w.ours && matches!(w.owner, Owner::Elevated | Owner::Closed))
}

/// Whether to paste into `window`.
pub fn paste_front(we_are_elevated: bool, window: Option<Window>) -> Front {
    match window {
        None => Front::Nothing,
        Some(w) if w.ours => Front::Nothing,
        Some(_) if is_closed_to_us(we_are_elevated, window) => Front::Refuses,
        Some(_) => Front::Ready,
    }
}

/// A number that tells the app in front from another, given its window, its process and its window class. The
/// process, except for the frame that Windows puts around Store apps: one process owns that frame for several
/// apps, so the window has to tell them apart. That is how others describe it, not something Microsoft Learn
/// says; if it is wrong, two windows count as two apps, and words are left on the clipboard rather than typed.
pub fn app_id(window: usize, process: u32, class: &str) -> u64 {
    if class == "ApplicationFrameWindow" {
        // Above every process number.
        (1 << 63) | window as u64
    } else {
        u64::from(process)
    }
}

/// What to answer when asked whether the talk key is down, when Windows itself says `down`. None: it does not
/// say. With a more privileged window in front, every key reads as up.
pub fn held(closed_to_us: bool, down: bool) -> Option<bool> {
    (!closed_to_us).then_some(down)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn window(ours: bool, owner: Owner) -> Option<Window> {
        Some(Window { ours, owner })
    }

    #[test]
    fn only_a_more_privileged_window_is_closed() {
        assert!(!is_closed_to_us(false, None));
        assert!(!is_closed_to_us(false, window(false, Owner::Normal)));
        assert!(is_closed_to_us(false, window(false, Owner::Elevated)));
        assert!(is_closed_to_us(false, window(false, Owner::Closed)));
        assert!(!is_closed_to_us(true, window(false, Owner::Elevated)));
    }

    #[test]
    fn nothing_is_pasted_into_nothing_or_ourselves() {
        assert_eq!(paste_front(false, None), Front::Nothing);
        assert_eq!(
            paste_front(false, window(true, Owner::Normal)),
            Front::Nothing
        );
        assert_eq!(
            paste_front(false, window(false, Owner::Elevated)),
            Front::Refuses
        );
        assert_eq!(
            paste_front(false, window(false, Owner::Normal)),
            Front::Ready
        );
    }

    #[test]
    fn an_app_is_its_process_and_a_store_app_its_frame() {
        assert_eq!(app_id(10, 7, "Notepad"), app_id(11, 7, "#32770"));
        assert_ne!(app_id(10, 7, "Notepad"), app_id(10, 8, "Notepad"));
        let (one, other) = (
            app_id(10, 7, "ApplicationFrameWindow"),
            app_id(11, 7, "ApplicationFrameWindow"),
        );
        assert_ne!(one, other);
        assert_ne!(one, app_id(10, 10, "Notepad"));
    }

    #[test]
    fn a_key_over_an_administrator_window_is_unknown_not_up() {
        assert_eq!(held(true, false), None);
        assert_eq!(held(false, false), Some(false));
        assert_eq!(held(false, true), Some(true));
    }
}
