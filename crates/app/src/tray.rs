//! The icon in the menu bar (the tray on Windows) and its menu, drawn from [`Menu`], and on a Mac the main menu.
//! Main thread only, and made once the event loop runs.

use std::sync::Arc;

use tray_icon::menu::accelerator::{Accelerator, Code, Modifiers};
use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu as NativeMenu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::app::Msg;
use crate::icon::{self, IconState, Look};
use crate::menu::{Action, Item, Menu};
use crate::messages as say;
use crate::workers::Post;

/// What a line of the main menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    /// An item of our own with this id.
    Own(&'static str),
    /// The system's own Close Window, which acts on the window in front.
    CloseWindow,
}

/// A line of the main menu, with the key that goes with Command.
// Windows has no such menu and reads only the key and the id.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct MainLine {
    label: &'static str,
    key: Code,
    does: Does,
}

/// The id of the line that opens the settings.
const SETTINGS: &str = "settings";

/// The Mac's main menu. Its keys work only while a window of Dhvani is in front. The tray's lines with the same ids
/// show the same keys.
const MAIN_MENU: &[MainLine] = &[
    MainLine {
        label: "Settings…",
        key: Code::Comma,
        does: Does::Own(SETTINGS),
    },
    MainLine {
        label: "Close Window",
        key: Code::KeyW,
        does: Does::CloseWindow,
    },
    MainLine {
        label: "Quit Dhvani",
        key: Code::KeyQ,
        does: Does::Own("quit"),
    },
];

/// Command and the key of the main menu's line with this id, on a Mac. Windows gets no keys: there the modifier
/// Command stands for is the Windows key, which muda 0.22 refuses in a menu (its `accelerator/windows.rs`), and
/// it then leaves the whole line out. That would take Quit from the menu.
fn keys_for(id: &str, windows: bool) -> Option<Accelerator> {
    if windows {
        return None;
    }
    MAIN_MENU
        .iter()
        .find(|line| matches!(line.does, Does::Own(own) if own == id))
        .map(|line| Accelerator::new(Modifiers::META, line.key))
}

/// The menu at the top of the screen. It lives for as long as this value does.
#[cfg(target_os = "macos")]
pub struct MainMenu {
    _bar: NativeMenu,
    menu: Submenu,
}

#[cfg(target_os = "macos")]
impl MainMenu {
    /// A Mac's main menu takes only submenus, so the lines go into one.
    pub fn install() -> tray_icon::menu::Result<MainMenu> {
        let menu = Submenu::new(say::APP, true);
        for line in MAIN_MENU {
            match line.does {
                Does::Own(id) => {
                    menu.append(&MenuItem::with_id(
                        id,
                        line.label,
                        true,
                        keys_for(id, false),
                    ))?;
                }
                // The system gives this one its key, Command+W.
                Does::CloseWindow => {
                    menu.append(&PredefinedMenuItem::close_window(Some(line.label)))?;
                }
            }
        }
        let bar = NativeMenu::new();
        bar.append(&menu)?;
        bar.init_for_nsapp();
        Ok(MainMenu { _bar: bar, menu })
    }

    /// The titles as the submenu holds them, for the log and check `app/98`.
    pub fn titles(&self) -> String {
        use tray_icon::menu::MenuItemKind;
        let titles: Vec<String> = self
            .menu
            .items()
            .iter()
            .filter_map(|item| match item {
                MenuItemKind::MenuItem(line) => Some(line.text()),
                MenuItemKind::Predefined(line) => Some(line.text()),
                _ => None,
            })
            .collect();
        titles.join(", ")
    }
}

pub struct Tray {
    tray: TrayIcon,
    menu: NativeMenu,
    drawn: Menu,
    state: IconState,
    look: Look,
}

/// Clicks come back as messages. Set once, before the icon is made.
pub fn listen(post: Post) {
    let menu = post.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if let Some(action) = Action::from_id(&event.id.0) {
            menu(Msg::Menu(action));
        }
    })));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        // Only a click: the pointer passing over the icon must not wake anything.
        if matches!(event, TrayIconEvent::Click { .. }) {
            post(Msg::Look);
        }
    }));
}

/// Where the icon is now. Windows lets the person choose a light or a dark taskbar at any time.
fn look_now() -> Look {
    #[cfg(windows)]
    let light = dhvani_platform::windows::extras::taskbar_is_light();
    #[cfg(not(windows))]
    let light = false;
    Look::of(cfg!(windows), light)
}

fn picture(state: IconState, look: Look) -> Option<Icon> {
    let picture = icon::draw(state, look);
    Icon::from_rgba(picture.rgba, picture.width, picture.height).ok()
}

/// A template is drawn in the menu bar's own colour.
#[cfg(target_os = "macos")]
fn with_picture(builder: TrayIconBuilder, icon: Icon, state: IconState) -> TrayIconBuilder {
    if state.is_template() {
        builder.with_icon_templated(icon)
    } else {
        builder.with_icon(icon)
    }
}

#[cfg(not(target_os = "macos"))]
fn with_picture(builder: TrayIconBuilder, icon: Icon, _: IconState) -> TrayIconBuilder {
    builder.with_icon(icon)
}

#[cfg(target_os = "macos")]
fn set_picture(tray: &TrayIcon, state: IconState, _: Look) -> tray_icon::Result<()> {
    if state.is_template() {
        tray.set_icon_templated(picture(state, Look::MenuBar))
    } else {
        tray.set_icon(picture(state, Look::MenuBar))
    }
}

#[cfg(not(target_os = "macos"))]
fn set_picture(tray: &TrayIcon, state: IconState, look: Look) -> tray_icon::Result<()> {
    tray.set_icon(picture(state, look))
}

/// An ampersand marks a mnemonic unless it is doubled, and a device's name may have one.
fn literal(label: &str) -> String {
    label.replace('&', "&&")
}

fn native(items: &[Item]) -> Vec<Box<dyn IsMenuItem>> {
    items
        .iter()
        .map(|item| -> Box<dyn IsMenuItem> {
            match item {
                Item::Separator => Box::new(PredefinedMenuItem::separator()),
                Item::Submenu { label, items } => {
                    let submenu = Submenu::new(literal(label), true);
                    for child in native(items) {
                        if let Err(error) = submenu.append(child.as_ref()) {
                            tracing::warn!("a menu line could not be added: {error}");
                        }
                    }
                    Box::new(submenu)
                }
                Item::Line {
                    label,
                    action,
                    checked,
                } => {
                    let id = action.as_ref().map_or_else(|| "text".into(), Action::id);
                    let label = literal(label);
                    let keys = keys_for(&id, cfg!(windows));
                    match checked {
                        Some(on) => Box::new(CheckMenuItem::with_id(
                            id,
                            label,
                            action.is_some(),
                            *on,
                            keys,
                        )),
                        None => Box::new(MenuItem::with_id(id, label, action.is_some(), keys)),
                    }
                }
            }
        })
        .collect()
}

fn build(model: &Menu) -> NativeMenu {
    let menu = NativeMenu::new();
    for item in native(&model.0) {
        if let Err(error) = menu.append(item.as_ref()) {
            tracing::warn!("a menu line could not be added: {error}");
        }
    }
    menu
}

impl Tray {
    pub fn new(model: &Menu, state: IconState) -> tray_icon::Result<Tray> {
        let menu = build(model);
        let mut builder = TrayIconBuilder::new()
            .with_tooltip(say::APP)
            .with_menu(Box::new(menu.clone()));
        let look = look_now();
        if let Some(icon) = picture(state, look) {
            builder = with_picture(builder, icon, state);
        }
        Ok(Tray {
            tray: builder.build()?,
            menu,
            drawn: model.clone(),
            state,
            look,
        })
    }

    /// `again` redraws even an unchanged menu: a click toggles a tick on its own.
    pub fn show(&mut self, model: &Menu, state: IconState, again: bool) {
        if again || *model != self.drawn {
            self.menu = build(model);
            self.tray.set_menu(Some(Box::new(self.menu.clone())));
            self.drawn = model.clone();
        }
        // A change of the taskbar's colour is seen at the next thing that happens: a key, or a click on the icon.
        let look = look_now();
        if state != self.state || look != self.look {
            self.state = state;
            self.look = look;
            if let Err(error) = set_picture(&self.tray, state, look) {
                tracing::warn!("the icon could not be changed: {error}");
            }
        }
    }

    /// The menu as the system's own objects hold it, for the tests.
    /// Where the icon sits, as `x,y,width,height` in pixels from the top left. A test cannot look at the menu
    /// bar, and on a Mac the icon's window belongs to the system, so the app is asked.
    #[cfg(feature = "e2e")]
    pub fn place(&self) -> Option<String> {
        let rect = self.tray.rect()?;
        Some(format!(
            "{:.0},{:.0},{},{}",
            rect.position.x, rect.position.y, rect.size.width, rect.size.height
        ))
    }

    #[cfg(feature = "e2e")]
    pub fn read_back(&self) -> String {
        use tray_icon::menu::MenuItemKind;
        fn write(items: Vec<MenuItemKind>, indent: usize, into: &mut String) {
            let pad = "  ".repeat(indent);
            for item in items {
                match item {
                    MenuItemKind::MenuItem(line) => {
                        let off = if line.is_enabled() { "" } else { " (off)" };
                        into.push_str(&format!("{pad}{}{off}\n", line.text()));
                    }
                    MenuItemKind::Check(line) => {
                        let tick = if line.is_checked() { "[x]" } else { "[ ]" };
                        let off = if line.is_enabled() { "" } else { " (off)" };
                        into.push_str(&format!("{pad}{tick} {}{off}\n", line.text()));
                    }
                    MenuItemKind::Submenu(sub) => {
                        into.push_str(&format!("{pad}{} >\n", sub.text()));
                        write(sub.items(), indent + 1, into);
                    }
                    MenuItemKind::Predefined(_) => {
                        into.push_str(&format!("{pad}---\n"));
                    }
                    MenuItemKind::Icon(_) => {}
                }
            }
        }
        let mut into = String::new();
        write(self.menu.items(), 0, &mut into);
        into
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_menu_is_three_lines_with_their_keys_and_ids() {
        let lines: Vec<(&str, Code, Does)> = MAIN_MENU
            .iter()
            .map(|line| (line.label, line.key, line.does))
            .collect();
        assert_eq!(
            lines,
            [
                ("Settings…", Code::Comma, Does::Own("settings")),
                ("Close Window", Code::KeyW, Does::CloseWindow),
                ("Quit Dhvani", Code::KeyQ, Does::Own("quit")),
            ]
        );
        assert!(Action::from_id("quit") == Some(Action::Quit));
        assert!(Action::from_id(SETTINGS) == Some(Action::Settings));
        assert!(keys_for("quit", false).is_some() && keys_for("settings", false).is_some());
        assert!(keys_for("text", false).is_none() && keys_for("setup", false).is_none());
    }

    #[test]
    fn no_menu_line_has_a_key_on_windows_so_quit_is_there() {
        for line in MAIN_MENU {
            if let Does::Own(id) = line.does {
                assert!(keys_for(id, true).is_none(), "{id} has a key");
            }
        }
        // muda adds a line only if it can take its key, so with none Quit is in the menu.
        assert!(keys_for("quit", true).is_none());
        assert!(Action::from_id("quit") == Some(Action::Quit));
    }
}
