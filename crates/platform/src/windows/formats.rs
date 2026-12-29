//! Which clipboard formats can be saved and put back, and how the text is written. No Windows calls.
//!
//! Standard formats and their numbers:
//! <https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats>

pub const CF_BITMAP: u32 = 2;
pub const CF_METAFILEPICT: u32 = 3;
pub const CF_DIB: u32 = 8;
pub const CF_PALETTE: u32 = 9;
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_ENHMETAFILE: u32 = 14;
pub const CF_DIBV5: u32 = 17;
pub const CF_OWNERDISPLAY: u32 = 0x0080;
pub const CF_DSPBITMAP: u32 = 0x0082;
pub const CF_DSPMETAFILEPICT: u32 = 0x0083;
pub const CF_DSPENHMETAFILE: u32 = 0x008E;
/// Private and application GDI formats: their handles are not ours to copy.
pub const CF_PRIVATE_AND_GDI: std::ops::RangeInclusive<u32> = 0x0200..=0x03FF;

/// More than this is not saved, and the user is told the earlier copy was replaced.
pub const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;

/// Registered formats that hold a pointer back into the program that copied, not data. Put back, they would
/// send a paste to an object that is gone.
const POINTERS: [&str; 2] = ["DataObject", "Ole Private Data"];

/// The formats that keep the text out of clipboard history and cloud sync, each with a 4-byte value.
/// <https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats>
pub const PRIVACY_FORMATS: [(&str, u32); 3] = [
    ("ExcludeClipboardContentFromMonitorProcessing", 0),
    ("CanIncludeInClipboardHistory", 0),
    ("CanUploadToCloudClipboard", 0),
];

/// How one format of the old clipboard is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAs {
    /// A block of memory: copied as bytes.
    Memory,
    /// A bitmap handle: copied with `CopyImage`.
    Bitmap,
}

/// Which of `present` (in the clipboard's order, with the name of registered formats) to copy, and how. What
/// is left out cannot be copied as memory, or Windows makes it again from what is kept.
pub fn save_plan(present: &[(u32, Option<String>)]) -> Vec<(u32, SaveAs)> {
    // Windows makes CF_BITMAP from either DIB format, so the handle is only needed when neither is there.
    let has_dib = present.iter().any(|(f, _)| *f == CF_DIB || *f == CF_DIBV5);
    present
        .iter()
        .filter_map(|(format, name)| {
            let how = match *format {
                CF_METAFILEPICT | CF_PALETTE | CF_ENHMETAFILE | CF_OWNERDISPLAY | CF_DSPBITMAP
                | CF_DSPMETAFILEPICT | CF_DSPENHMETAFILE => return None,
                f if CF_PRIVATE_AND_GDI.contains(&f) => return None,
                CF_BITMAP if has_dib => return None,
                CF_BITMAP => SaveAs::Bitmap,
                _ if name.as_deref().is_some_and(|n| POINTERS.contains(&n)) => return None,
                _ => SaveAs::Memory,
            };
            Some((*format, how))
        })
        .collect()
}

/// Whether what was copied counts as the user's clipboard. `present` is how many formats were there, `copied`
/// how many could be copied.
pub fn is_kept(present: usize, copied: usize, too_big: bool) -> bool {
    !too_big && (present == 0 || copied > 0)
}

/// `text` as CF_UNICODETEXT wants it: UTF-16, lines ending in CR LF, ending in NUL.
pub fn clipboard_units(text: &str) -> Vec<u16> {
    let mut units = Vec::with_capacity(text.len() + 1);
    let mut before = None;
    for unit in text.encode_utf16() {
        match unit {
            // A NUL would cut the text off there.
            0 => continue,
            0x0A if before != Some(0x0D) => units.extend([0x0D, 0x0A]),
            _ => units.push(unit),
        }
        before = Some(unit);
    }
    units.push(0);
    units
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formats(list: &[u32]) -> Vec<(u32, Option<String>)> {
        list.iter().map(|&f| (f, None)).collect()
    }

    #[test]
    fn a_bitmap_handle_is_copied_only_without_a_dib() {
        assert_eq!(
            save_plan(&formats(&[CF_BITMAP, CF_DIB, CF_DIBV5])),
            [(CF_DIB, SaveAs::Memory), (CF_DIBV5, SaveAs::Memory)]
        );
        assert_eq!(
            save_plan(&formats(&[CF_BITMAP])),
            [(CF_BITMAP, SaveAs::Bitmap)]
        );
    }

    #[test]
    fn handles_that_are_not_memory_are_left_out() {
        let odd = [
            CF_METAFILEPICT,
            CF_PALETTE,
            CF_ENHMETAFILE,
            CF_OWNERDISPLAY,
            CF_DSPBITMAP,
            CF_DSPMETAFILEPICT,
            CF_DSPENHMETAFILE,
            0x0200,
            0x0300,
            0x03FF,
        ];
        assert!(save_plan(&formats(&odd)).is_empty());
        // Order is kept, and registered formats like HTML are memory.
        let present = vec![
            (0xC0F1, Some("HTML Format".to_owned())),
            (CF_UNICODETEXT, None),
            (0xC009, Some("DataObject".to_owned())),
            (0xC013, Some("Ole Private Data".to_owned())),
        ];
        assert_eq!(
            save_plan(&present),
            [(0xC0F1, SaveAs::Memory), (CF_UNICODETEXT, SaveAs::Memory)]
        );
    }

    #[test]
    fn what_counts_as_kept() {
        // An empty clipboard is put back as empty.
        assert!(is_kept(0, 0, false));
        assert!(is_kept(3, 1, false));
        // Something was there and none of it could be copied, or it was too big.
        assert!(!is_kept(2, 0, false));
        assert!(!is_kept(2, 2, true));
    }

    #[test]
    fn the_text_is_utf16_with_windows_line_ends() {
        assert_eq!(clipboard_units("a\nb"), [97, 13, 10, 98, 0]);
        assert_eq!(clipboard_units("a\r\nb\0c"), [97, 13, 10, 98, 99, 0]);
        assert_eq!(clipboard_units(""), [0]);
        let telugu = clipboard_units("రేపు");
        assert_eq!(telugu.len(), 5);
        assert_eq!(String::from_utf16_lossy(&telugu[..4]), "రేపు");
    }

    #[test]
    fn all_three_privacy_formats_say_no() {
        assert_eq!(PRIVACY_FORMATS.len(), 3);
        assert!(PRIVACY_FORMATS.iter().all(|&(_, value)| value == 0));
    }
}
