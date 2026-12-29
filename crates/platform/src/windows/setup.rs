//! The first-run window: [`dhvani_core::SetupWindow`]. What it shows is decided in [`super::setup_layout`].
//!
//! Everything to click is a real Windows button that draws itself
//! (<https://learn.microsoft.com/en-us/windows/win32/controls/button-types-and-styles#owner-drawn-buttons>), so
//! that the Tab key and screen readers reach it. Each button's own procedure is wrapped
//! (<https://learn.microsoft.com/en-us/windows/win32/winmsg/using-window-procedures#subclassing-a-window>),
//! because the program's message loop does no dialog keyboard handling: Tab, Enter and Esc are handled there.
//!
//! Windows calls back into these procedures from inside many calls, so no state stays borrowed across a call
//! that shows, creates or destroys a window.

#[cfg(windows)]
pub use system::WindowsSetup;

#[cfg(windows)]
mod system {
    use std::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::ptr::NonNull;

    use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use ::windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
    use ::windows::Win32::Graphics::Gdi::{
        BeginPaint, EndPaint, GetMonitorInfoW, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST,
        MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
    };
    use ::windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT};
    use ::windows::Win32::UI::HiDpi::{
        AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI,
    };
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, SetFocus};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        BN_CLICKED, BS_OWNERDRAW, CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow,
        GWLP_USERDATA, GWLP_WNDPROC, GetDlgCtrlID, GetDlgItem, GetForegroundWindow,
        GetNextDlgTabItem, GetParent, GetWindowLongPtrW, HMENU, IDC_ARROW, IsWindowVisible,
        LoadCursorW, PostMessageW, SW_HIDE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER,
        SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, UIS_CLEAR,
        UISF_HIDEFOCUS, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CHANGEUISTATE, WM_CLOSE,
        WM_COMMAND, WM_DPICHANGED, WM_DRAWITEM, WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WNDPROC,
        WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_DISABLED, WS_MINIMIZEBOX, WS_OVERLAPPED,
        WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    };
    use ::windows::core::{PCWSTR, w};

    use dhvani_core::{Event, EventSender, SetupEvent, SetupState, SetupWindow};

    use crate::windows::PlatformError;
    use crate::windows::draw::Painter;
    use crate::windows::scene::{INK, Rect, SHEET, Shape, Stroke};
    use crate::windows::setup_layout::{
        Action, Control, HEIGHT, Screen, WIDTH, screen, window_scale,
    };
    use crate::windows::sys::{self, DpiAware};

    const CLASS: &str = "DhvaniSetup";
    const WM_CLICKED: u32 = WM_APP + 1;
    const VK_TAB: usize = 0x09;
    const VK_RETURN: usize = 0x0D;
    const VK_SHIFT: i32 = 0x10;
    const VK_ESCAPE: usize = 0x1B;
    const STYLE: WINDOW_STYLE = WINDOW_STYLE(
        WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0,
    );

    #[derive(Default)]
    struct View {
        state: Option<SetupState>,
        screen: Screen,
        /// The list of other keys is open.
        choosing: bool,
        /// Pixels to the unit.
        scale: f32,
    }

    struct Inner {
        window: HWND,
        painter: Painter,
        events: EventSender,
        view: RefCell<View>,
        target: RefCell<Option<ID2D1DCRenderTarget>>,
    }

    impl Inner {
        fn send(&self, event: SetupEvent) {
            // Only queues.
            (self.events)(Event::Setup(event));
        }

        fn draw(&self, dc: HDC, size: (i32, i32), scale: f32, shapes: &[Shape]) {
            let Ok(mut target) = self.target.try_borrow_mut() else {
                return;
            };
            if target.is_none() {
                *target = self.painter.target().ok();
            }
            let Some(ready) = target.as_ref() else {
                return;
            };
            if self
                .painter
                .paint(ready, dc, size, scale, Some(SHEET), shapes)
                .is_err()
            {
                // The graphics device can be lost; the next paint makes a new target.
                *target = None;
                tracing::warn!("the setup window could not be drawn");
            }
        }

        fn paint(&self) {
            let mut paint = PAINTSTRUCT::default();
            // SAFETY: called while handling WM_PAINT for our window; EndPaint follows.
            let dc = unsafe { BeginPaint(self.window, &mut paint) };
            if let Ok(view) = self.view.try_borrow() {
                let size = (
                    (WIDTH * view.scale).round() as i32,
                    (HEIGHT * view.scale).round() as i32,
                );
                self.draw(dc, size, view.scale, &view.screen.shapes);
            }
            // SAFETY: ends the painting begun above.
            let _ = unsafe { EndPaint(self.window, &paint) };
        }

        /// Draws one button.
        fn draw_item(&self, item: &DRAWITEMSTRUCT) {
            let Ok(view) = self.view.try_borrow() else {
                return;
            };
            let id = item.CtlID as u16;
            let Some(control) = view.screen.controls.iter().find(|c| c.id == id) else {
                return;
            };
            let mut shapes = control.shapes.clone();
            let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
            if focused && item.itemState.0 & ODS_NOFOCUSRECT.0 == 0 {
                shapes.push(Shape::Box {
                    rect: Rect::new(0.0, 0.0, control.rect.w, control.rect.h).inset(4.0),
                    radius: 8.0,
                    fill: None,
                    stroke: Some(Stroke {
                        color: INK,
                        width: 2.0,
                    }),
                });
            }
            let r = item.rcItem;
            self.draw(
                item.hDC,
                (r.right - r.left, r.bottom - r.top),
                view.scale,
                &shapes,
            );
        }

        /// The DPI and the free area of the monitor that holds `window`.
        fn monitor(window: HWND) -> (u32, RECT) {
            // SAFETY: a stale or null window gives the nearest monitor.
            let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
            let (mut x, mut y) = (96, 96);
            // SAFETY: writes two numbers into locals.
            if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_err() {
                x = 96;
            }
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: a local structure with its size set.
            if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                info.rcWork = RECT {
                    left: 0,
                    top: 0,
                    right: 1280,
                    bottom: 720,
                };
            }
            (x, info.rcWork)
        }

        /// Sizes the window for the screen it is on. With `center`, also puts it in the middle.
        fn size(&self, anchor: HWND, dpi: Option<u32>, center: bool) {
            let (monitor_dpi, work) = Self::monitor(anchor);
            let dpi = dpi.unwrap_or(monitor_dpi);
            let mut frame = RECT::default();
            // SAFETY: writes the borders and title bar around an empty client area into `frame`.
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-adjustwindowrectexfordpi
            if unsafe {
                AdjustWindowRectExForDpi(&mut frame, STYLE, false, WINDOW_EX_STYLE(0), dpi)
            }
            .is_err()
            {
                frame = RECT::default();
            }
            let border = (frame.right - frame.left, frame.bottom - frame.top);
            let area = (work.right - work.left, work.bottom - work.top);
            let scale = window_scale(dpi as f32 / 96.0, area, border);
            self.view.borrow_mut().scale = scale;
            let width = (WIDTH * scale).round() as i32 + border.0;
            let height = (HEIGHT * scale).round() as i32 + border.1;
            let (x, y) = if center {
                (
                    work.left + (area.0 - width) / 2,
                    work.top + ((area.1 - height) / 2).max(0),
                )
            } else {
                let mut now = RECT::default();
                // SAFETY: writes our window's rectangle into a local.
                let _ = unsafe {
                    ::windows::Win32::UI::WindowsAndMessaging::GetWindowRect(self.window, &mut now)
                };
                (now.left, now.top)
            };
            // SAFETY: our own window.
            if unsafe {
                SetWindowPos(
                    self.window,
                    None,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
            .is_err()
            {
                tracing::warn!("the setup window could not be sized");
            }
        }

        /// The buttons that exist now.
        fn buttons(&self, ids: &[u16]) -> Vec<(u16, HWND)> {
            ids.iter()
                .filter_map(|&id| {
                    // SAFETY: looks for a child of our window.
                    let button = unsafe { GetDlgItem(Some(self.window), i32::from(id)) };
                    button.ok().map(|button| (id, button))
                })
                .collect()
        }

        /// Lays the window out again from the state. Buttons are made anew only when they changed.
        /// `all`: the scale changed, so every button has to move.
        fn refresh(&self, all: bool) {
            let Ok(mut view) = self.view.try_borrow_mut() else {
                return;
            };
            let Some(state) = &view.state else {
                return;
            };
            let next = screen(state, view.choosing, &self.painter);
            let same = |a: &Control, b: &Control| {
                a.id == b.id && a.rect == b.rect && a.name == b.name && a.enabled == b.enabled
            };
            let unchanged = !all
                && next.controls.len() == view.screen.controls.len()
                && next
                    .controls
                    .iter()
                    .zip(&view.screen.controls)
                    .all(|(a, b)| same(a, b));
            let old: Vec<u16> = view.screen.controls.iter().map(|c| c.id).collect();
            view.screen = next;
            let scale = view.scale;
            let controls: Vec<Control> = view.screen.controls.clone();
            // Windows calls us back while windows come and go.
            drop(view);
            if !unchanged {
                // SAFETY: takes nothing; null when another program has the focus.
                let focus = unsafe { GetFocus() };
                let mut focused = None;
                for (id, button) in self.buttons(&old) {
                    if button == focus {
                        focused = Some(id);
                    }
                    // SAFETY: our own child window.
                    let _ = unsafe { DestroyWindow(button) };
                }
                for control in &controls {
                    self.button(control, scale);
                }
                if let Some(id) = focused {
                    // The button with the same job, or the first that can be used.
                    let next = controls
                        .iter()
                        .find(|c| c.id == id && c.enabled)
                        .or_else(|| controls.iter().find(|c| c.enabled));
                    if let Some(control) = next {
                        self.focus(control.id);
                    }
                }
            }
            // SAFETY: our own window; asks for a repaint of it and its children.
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
                for (_, button) in self.buttons(&controls.iter().map(|c| c.id).collect::<Vec<_>>())
                {
                    let _ = InvalidateRect(Some(button), None, false);
                }
            }
        }

        fn button(&self, control: &Control, scale: f32) {
            let name = sys::wide(&control.name);
            let mut style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32);
            if !control.enabled {
                style |= WS_DISABLED;
            }
            let at = |v: f32| (v * scale).round() as i32;
            let Ok(instance) = sys::instance() else {
                return;
            };
            // SAFETY: a child of our window with a system class; the name outlives the call, and for a child
            // the menu argument is its id.
            let button = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("BUTTON"),
                    PCWSTR(name.as_ptr()),
                    style,
                    at(control.rect.x),
                    at(control.rect.y),
                    at(control.rect.w),
                    at(control.rect.h),
                    Some(self.window),
                    Some(HMENU(usize::from(control.id) as *mut _)),
                    Some(instance),
                    None,
                )
            };
            let Ok(button) = button else {
                tracing::warn!("a button could not be made");
                return;
            };
            // SAFETY: keeps the button's own procedure in its user data, then puts ours before it. Ours reads
            // the data only after it is set, on this thread.
            unsafe {
                let own = GetWindowLongPtrW(button, GWLP_WNDPROC);
                SetWindowLongPtrW(button, GWLP_USERDATA, own);
                SetWindowLongPtrW(button, GWLP_WNDPROC, wrapped as *const () as isize);
            }
        }

        fn focus(&self, id: u16) {
            // SAFETY: looks for a child of our window and gives it the keyboard.
            unsafe {
                if let Ok(button) = GetDlgItem(Some(self.window), i32::from(id)) {
                    let _ = SetFocus(Some(button));
                }
            }
        }

        /// Moves the keyboard to the next button, or the one before. From the window itself, to the first.
        fn tab(&self, from: Option<HWND>) {
            // Windows hides the focus ring until the keyboard is used, and nobody else tells it here.
            // https://learn.microsoft.com/en-us/windows/win32/menurc/wm-changeuistate
            let show = (UIS_CLEAR | (UISF_HIDEFOCUS << 16)) as usize;
            // SAFETY: plain messages and questions about our own window and its buttons.
            unsafe {
                SendMessageW(
                    self.window,
                    WM_CHANGEUISTATE,
                    Some(WPARAM(show)),
                    Some(LPARAM(0)),
                );
                let back = from.is_some() && GetKeyState(VK_SHIFT) < 0;
                if let Ok(next) = GetNextDlgTabItem(self.window, from, back) {
                    let _ = SetFocus(Some(next));
                }
            }
        }

        fn clicked(&self, id: u16) {
            let action = {
                let Ok(view) = self.view.try_borrow() else {
                    return;
                };
                view.screen
                    .controls
                    .iter()
                    .find(|c| c.id == id && c.enabled)
                    .map(|c| c.action)
            };
            match action {
                Some(Action::Send(event)) => self.send(event),
                Some(Action::UseKey(keys)) => {
                    self.view.borrow_mut().choosing = false;
                    self.send(SetupEvent::UseHotkey(keys));
                    self.refresh(false);
                }
                Some(Action::ChooseKey(open)) => {
                    self.view.borrow_mut().choosing = open;
                    self.refresh(false);
                }
                None => {}
            }
        }

        fn close(&self) {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            if let Ok(mut view) = self.view.try_borrow_mut() {
                view.choosing = false;
            }
        }

        fn visible(&self) -> bool {
            // SAFETY: our own window.
            unsafe { IsWindowVisible(self.window) }.as_bool()
        }
    }

    fn inner<'a>(window: HWND) -> Option<&'a Inner> {
        // SAFETY: GWLP_USERDATA of our window holds the Inner set in `new`, or zero.
        let inner = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Inner;
        // SAFETY: it is freed only after the window is destroyed, and only this thread runs the procedures.
        unsafe { inner.as_ref() }
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        sys::guard(window, message, wparam, lparam, || {
            let inner = inner(window)?;
            match message {
                WM_PAINT => inner.paint(),
                // Everything is painted in WM_PAINT; erasing first would flicker.
                WM_ERASEBKGND => return Some(LRESULT(1)),
                WM_DRAWITEM => {
                    // SAFETY: for WM_DRAWITEM, lparam points to a DRAWITEMSTRUCT for the duration of the call.
                    let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
                    inner.draw_item(item);
                    return Some(LRESULT(1));
                }
                WM_COMMAND if (wparam.0 >> 16) as u32 == BN_CLICKED => {
                    // Handled once the button is done with its click, because the answer may destroy it.
                    // SAFETY: a plain message to our own window.
                    let posted = unsafe {
                        PostMessageW(
                            Some(window),
                            WM_CLICKED,
                            WPARAM(wparam.0 & 0xFFFF),
                            LPARAM(0),
                        )
                    };
                    if posted.is_err() {
                        tracing::warn!("a click was lost");
                    }
                }
                WM_CLICKED => inner.clicked(wparam.0 as u16),
                // The window itself has the keyboard after the user comes back to it from another program.
                WM_KEYDOWN if wparam.0 == VK_TAB => inner.tab(None),
                WM_KEYDOWN if wparam.0 == VK_ESCAPE => {
                    // SAFETY: a plain message to our own window.
                    let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
                WM_CLOSE => {
                    inner.close();
                    inner.send(SetupEvent::Closed);
                }
                WM_DPICHANGED => {
                    // https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged
                    let dpi = (wparam.0 & 0xFFFF) as u32;
                    // SAFETY: lparam points to the rectangle Windows suggests, for this call.
                    let suggested = unsafe { *(lparam.0 as *const RECT) };
                    // SAFETY: our own window.
                    let _ = unsafe {
                        SetWindowPos(
                            window,
                            None,
                            suggested.left,
                            suggested.top,
                            suggested.right - suggested.left,
                            suggested.bottom - suggested.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        )
                    };
                    inner.size(window, Some(dpi), false);
                    inner.refresh(true);
                }
                _ => return None,
            }
            Some(LRESULT(0))
        })
    }

    /// The keyboard on a button. None: the button handles the message itself.
    fn keyboard(button: HWND, message: u32, key: usize, repeated: bool) -> Option<LRESULT> {
        if message != WM_KEYDOWN {
            return None;
        }
        // SAFETY: the parent of a live button.
        let parent = unsafe { GetParent(button) }.unwrap_or_default();
        match key {
            VK_TAB => inner(parent)?.tab(Some(button)),
            VK_RETURN if repeated => {}
            VK_RETURN => {
                // SAFETY: tells the parent what a mouse click would.
                unsafe {
                    let id = GetDlgCtrlID(button) as usize;
                    SendMessageW(parent, WM_COMMAND, Some(WPARAM(id)), Some(LPARAM(0)));
                }
            }
            VK_ESCAPE => {
                // SAFETY: a plain message to the parent.
                let _ = unsafe { PostMessageW(Some(parent), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Stands before a button's own procedure, for the keyboard.
    unsafe extern "system" fn wrapped(
        button: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: the user data holds the button's own procedure, stored before this one was put in place.
        let own = unsafe { GetWindowLongPtrW(button, GWLP_USERDATA) };
        // SAFETY: `own` is what GetWindowLongPtrW(GWLP_WNDPROC) returned, or zero, which is None.
        let own: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(own) };
        // Bit 30: the key was down already. A held Enter must not click through one step after another.
        // https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-keydown
        let repeated = lparam.0 & (1 << 30) != 0;
        // A panic must not cross into Windows.
        let handled = catch_unwind(AssertUnwindSafe(|| {
            keyboard(button, message, wparam.0, repeated)
        }));
        if let Ok(Some(result)) = handled {
            return result;
        }
        // SAFETY: passes the message to the procedure the button had, with the arguments Windows gave.
        unsafe {
            match own {
                Some(_) => CallWindowProcW(own, button, message, wparam, lparam),
                None => DefWindowProcW(button, message, wparam, lparam),
            }
        }
    }

    /// The setup window. Make it and call it on the thread that runs the message loop.
    pub struct WindowsSetup {
        /// Owned: from `Box::leak` in `new`, freed in `drop`.
        inner: NonNull<Inner>,
    }

    impl WindowsSetup {
        pub fn new(events: EventSender) -> Result<WindowsSetup, PlatformError> {
            let _aware = DpiAware::new();
            let class = sys::wide(CLASS);
            // SAFETY: loads a cursor that belongs to the system.
            let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok();
            sys::register_class(&class, Some(procedure), cursor)?;
            let painter = Painter::new()?;
            let instance = sys::instance()?;
            let title = sys::wide("Dhvani");
            // SAFETY: a registered class and names that outlive the call. Created hidden.
            let window = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    PCWSTR(class.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    STYLE,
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
            let inner = NonNull::from(Box::leak(Box::new(Inner {
                window,
                painter,
                events,
                view: RefCell::new(View::default()),
                target: RefCell::new(None),
            })));
            // SAFETY: Inner stays where it is until Drop, which destroys the window before freeing it.
            unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, inner.as_ptr() as isize) };
            Ok(WindowsSetup { inner })
        }

        fn inner(&self) -> &Inner {
            // SAFETY: valid until Drop, and only ever used through shared references.
            unsafe { self.inner.as_ref() }
        }
    }

    impl SetupWindow for WindowsSetup {
        fn open(&mut self, state: &SetupState) {
            let inner = self.inner();
            let _aware = DpiAware::new();
            let was_visible = inner.visible();
            inner.view.borrow_mut().state = Some(state.clone());
            if !was_visible {
                // SAFETY: takes nothing; the window the user is in decides the screen.
                let front = unsafe { GetForegroundWindow() };
                inner.size(front, None, true);
                // The window may have landed on a screen with another scale than the one it was made on.
                // SAFETY: our own window.
                let dpi = unsafe { GetDpiForWindow(inner.window) };
                if dpi > 0 {
                    inner.size(inner.window, Some(dpi), true);
                }
            }
            inner.refresh(!was_visible);
            // SAFETY: shows our window and asks for the focus. Windows may refuse and flash the taskbar.
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow
            unsafe {
                let _ = ShowWindow(inner.window, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(inner.window);
            }
            let first = {
                let view = inner.view.borrow();
                view.screen
                    .controls
                    .iter()
                    .rev()
                    .find(|c| c.enabled)
                    .map(|c| c.id)
            };
            if let Some(id) = first {
                inner.focus(id);
            }
        }

        fn update(&mut self, state: &SetupState) {
            let inner = self.inner();
            if !inner.visible() {
                return;
            }
            let _aware = DpiAware::new();
            inner.view.borrow_mut().state = Some(state.clone());
            inner.refresh(false);
        }

        fn close(&mut self) {
            self.inner().close();
        }

        fn is_front(&self) -> bool {
            let inner = self.inner();
            // SAFETY: takes nothing.
            inner.visible() && unsafe { GetForegroundWindow() } == inner.window
        }
    }

    impl Drop for WindowsSetup {
        fn drop(&mut self) {
            let window = self.inner().window;
            // SAFETY: clears the pointer first, so that no message reaches Inner while the window goes; then
            // destroys our window and its buttons on the thread that made them.
            unsafe {
                SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                if DestroyWindow(window).is_err() {
                    return;
                }
            }
            // SAFETY: from Box::leak in `new`; nothing points to it any more.
            drop(unsafe { Box::from_raw(self.inner.as_ptr()) });
        }
    }
}
