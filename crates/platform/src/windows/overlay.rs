//! The pill on screen: [`dhvani_core::Overlay`].
//!
//! A window that is always on top, never takes the focus and lets the mouse through to whatever is under it,
//! drawn with its own transparency (<https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow>).
//! Its extended styles: <https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles>.
//!
//! What it says and where it goes is decided in [`super::pill`].

#[cfg(windows)]
pub use system::WindowsOverlay;

#[cfg(windows)]
mod system {
    use ::windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use ::windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
    use ::windows::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
        GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromWindow, SelectObject,
    };
    use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, HTTRANSPARENT, HWND_TOPMOST,
        MA_NOACTIVATE, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowPos, ShowWindow,
        SystemParametersInfoW, ULW_ALPHA, UpdateLayeredWindow, WM_MOUSEACTIVATE, WM_NCHITTEST,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        WS_POPUP,
    };
    use ::windows::core::PCWSTR;

    use dhvani_core::{Overlay, OverlayState};

    use crate::windows::PlatformError;
    use crate::windows::draw::Painter;
    use crate::windows::pill::{Levels, Picture, picture, position};
    use crate::windows::sys::{self, DpiAware};

    const CLASS: &str = "DhvaniPill";

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        sys::guard(window, message, wparam, lparam, || match message {
            // The mouse goes through to whatever is below, and a click never activates us.
            WM_NCHITTEST => Some(LRESULT(HTTRANSPARENT as isize)),
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            _ => None,
        })
    }

    /// A bitmap with transparency to draw into, and the device context that holds it.
    struct Surface {
        dc: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
        size: (i32, i32),
    }

    impl Surface {
        fn new(size: (i32, i32)) -> Result<Surface, PlatformError> {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: size.0,
                    // Negative: the first row is the top one.
                    biHeight: -size.1,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            // SAFETY: a memory device context compatible with the screen; deleted on drop.
            let dc = unsafe { CreateCompatibleDC(None) };
            if dc.is_invalid() {
                return Err(PlatformError::last("CreateCompatibleDC"));
            }
            let mut bits = std::ptr::null_mut();
            // SAFETY: `info` describes a 32-bit bitmap without a colour table; `bits` receives its memory, which
            // lives as long as the bitmap.
            // https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-createdibsection
            let bitmap =
                unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) };
            let bitmap = match bitmap {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    // SAFETY: the context made above.
                    let _ = unsafe { DeleteDC(dc) };
                    return Err(PlatformError::new("CreateDIBSection", &error));
                }
            };
            // SAFETY: both are ours; the previous object is selected back before deleting.
            let previous = unsafe { SelectObject(dc, HGDIOBJ(bitmap.0)) };
            Ok(Surface {
                dc,
                bitmap,
                previous,
                size,
            })
        }
    }

    impl Drop for Surface {
        fn drop(&mut self) {
            // SAFETY: undoes `new` in reverse order, once.
            unsafe {
                SelectObject(self.dc, self.previous);
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                let _ = DeleteDC(self.dc);
            }
        }
    }

    /// Where the pill is being shown: chosen when it appears, so that it does not jump during a dictation.
    #[derive(Clone, Copy)]
    struct Screen {
        work: (i32, i32, i32, i32),
        scale: f32,
    }

    /// The screen of the window the user is working in.
    fn screen() -> Screen {
        // SAFETY: takes nothing; a null window makes MonitorFromWindow pick the primary screen.
        let monitor = unsafe { MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the structure is local and its size is set.
        let work = if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let r = info.rcWork;
            (r.left, r.top, r.right, r.bottom)
        } else {
            (0, 0, 1280, 720)
        };
        let (mut x, mut y) = (96, 96);
        // SAFETY: the two numbers are written into locals.
        // https://learn.microsoft.com/en-us/windows/win32/api/shellscalingapi/nf-shellscalingapi-getdpiformonitor
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_err() {
            x = 96;
        }
        Screen {
            work,
            scale: x as f32 / 96.0,
        }
    }

    /// Whether the user switched animations off, so that the leaves stay still.
    fn reduce_motion() -> bool {
        let mut animate = ::windows::core::BOOL(1);
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through the pointer.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut animate).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        read.is_ok() && !animate.as_bool()
    }

    /// The pill. Make it and call it on the thread that runs the message loop.
    pub struct WindowsOverlay {
        window: HWND,
        painter: Painter,
        target: Option<ID2D1DCRenderTarget>,
        surface: Option<Surface>,
        levels: Levels,
        screen: Option<Screen>,
    }

    impl WindowsOverlay {
        pub fn new() -> Result<WindowsOverlay, PlatformError> {
            let _aware = DpiAware::new();
            let class = sys::wide(CLASS);
            sys::register_class(&class, Some(procedure), None)?;
            let instance = sys::instance()?;
            // SAFETY: a registered class, a name that outlives the call, no creation data.
            let window = unsafe {
                CreateWindowExW(
                    WS_EX_LAYERED
                        | WS_EX_TRANSPARENT
                        | WS_EX_NOACTIVATE
                        | WS_EX_TOOLWINDOW
                        | WS_EX_TOPMOST,
                    PCWSTR(class.as_ptr()),
                    PCWSTR::null(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance),
                    None,
                )
            }?;
            Ok(WindowsOverlay {
                window,
                painter: Painter::new()?,
                target: None,
                surface: None,
                levels: Levels::default(),
                screen: None,
            })
        }

        fn hide(&mut self) {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            self.screen = None;
        }

        fn draw(&mut self, picture: &Picture, screen: Screen) -> Result<(), PlatformError> {
            let size = (
                (picture.width * screen.scale).ceil() as i32,
                (picture.height * screen.scale).ceil() as i32,
            );
            if self.surface.as_ref().is_none_or(|s| s.size != size) {
                self.surface = Some(Surface::new(size)?);
            }
            let Some(surface) = &self.surface else {
                return Ok(());
            };
            let target = match &self.target {
                Some(target) => target.clone(),
                None => self.target.insert(self.painter.target()?).clone(),
            };
            if let Err(error) = self.painter.paint(
                &target,
                surface.dc,
                size,
                screen.scale,
                None,
                &picture.shapes,
            ) {
                // The graphics device can be lost; the next call makes a new target.
                self.target = None;
                return Err(PlatformError::new("drawing the pill", &error));
            }
            let (x, y) = position(screen.work, size, screen.scale);
            let at = POINT { x, y };
            let extent = SIZE {
                cx: size.0,
                cy: size.1,
            };
            let origin = POINT::default();
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            // SAFETY: our layered window and our surface; every pointer is to a local that outlives the call.
            unsafe {
                UpdateLayeredWindow(
                    self.window,
                    None,
                    Some(&at),
                    Some(&extent),
                    Some(surface.dc),
                    Some(&origin),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )
            }?;
            Ok(())
        }
    }

    impl Overlay for WindowsOverlay {
        fn show(&mut self, state: OverlayState) {
            match state {
                OverlayState::Listening { level, .. }
                | OverlayState::HandsFree { level, .. }
                | OverlayState::EndingSoon { level, .. } => self.levels.push(level),
                OverlayState::Starting | OverlayState::Hidden => self.levels.clear(),
                _ => {}
            }
            let _aware = DpiAware::new();
            let Some(picture) = picture(&state, &self.levels, reduce_motion(), &self.painter)
            else {
                self.hide();
                return;
            };
            let appearing = self.screen.is_none();
            let screen = self.screen.unwrap_or_else(screen);
            if let Err(error) = self.draw(&picture, screen) {
                // Not marked as showing, so that the next picture shows the window.
                tracing::warn!(%error, "the pill could not be drawn");
                return;
            }
            self.screen = Some(screen);
            if appearing {
                // SAFETY: our own window; this shows it without giving it the focus.
                let _ = unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
            }
            // Other windows that stay on top may have covered it.
            // SAFETY: our own window; only its place in the order changes.
            let raised = unsafe {
                SetWindowPos(
                    self.window,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                )
            };
            if raised.is_err() {
                tracing::debug!("the pill could not be raised");
            }
        }
    }

    impl Drop for WindowsOverlay {
        fn drop(&mut self) {
            // SAFETY: our own window, destroyed once on the thread that made it.
            let _ = unsafe { DestroyWindow(self.window) };
        }
    }
}
