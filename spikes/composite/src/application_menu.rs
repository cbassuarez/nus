//! One command catalog for the native application menu and F10 menu.
//! Linux keeps an in-window menu without introducing a GTK runtime.
use crate::app::{Action, App, KeyIn, PaletteMode, Pane};
use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};
use cef::{ImplBrowser, ImplFrame};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command { Settings, Quit, NewTab, NewShell, NewWindow, NewPrivateWindow, ReportBug, RequestFeature, CloseTab, CloseWindow, Reopen, Undo, Redo, Cut, Copy, Paste, SelectAll, Find, ZoomIn, ZoomOut, ZoomReset, Home, Downloads, Palette, Sidebar, Reload, HardReload, Fullscreen, Split, History, Devtools, Hatch, Minimize, NextTab, PreviousTab, Welcome }

/// AppKit sends accelerators through the process menu, outside winit's
/// per-window key handler. Use the same destination to enable and run them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target { Main, Hatch, Little, Pip }

impl Target {
    fn accepts(self, command: Command) -> bool {
        use Command::*;
        match self {
            Self::Pip => matches!(command, Quit | CloseTab | CloseWindow),
            Self::Little => matches!(command, Quit | CloseTab | CloseWindow | Minimize |
                Undo | Redo | Cut | Copy | Paste | SelectAll | Reload | HardReload | ZoomIn | ZoomOut | ZoomReset),
            Self::Main | Self::Hatch => true,
        }
    }

    fn enabled(self, app: &App, command: Command) -> bool {
        self.accepts(command) && match self {
            Self::Main => app.command_enabled(command),
            Self::Hatch => app.hatch_accepts_input() && match command {
                Command::Quit | Command::CloseWindow | Command::CloseTab | Command::Minimize |
                Command::Hatch | Command::NewShell | Command::NewWindow | Command::NewPrivateWindow => true,
                Command::PreviousTab | Command::NextTab => app.hatch_state.work.iter().any(|row| row.target.window != 0),
                _ => !app.hatch_state.overview && app.hatch_tab().is_some() && app.command_enabled(command),
            },
            Self::Little => matches!(command, Command::Quit | Command::CloseTab | Command::CloseWindow | Command::Minimize)
                || app.little.as_ref().is_some_and(|l| !l.document_blocked()),
            Self::Pip => true,
        }
    }

    pub fn dispatch(self, app: &mut App, command: Command) {
        if !self.accepts(command) { return; }
        match self {
            Self::Pip => app.close_pip(),
            Self::Little => app.little_command(command),
            Self::Hatch => {
                use crate::hatch::Hit;
                if !self.enabled(app, command) { return; }
                match command {
                    Command::Hatch | Command::CloseWindow | Command::CloseTab | Command::Minimize => app.hide_hatch(),
                    Command::NewShell => app.hatch_click(Hit::New),
                    Command::NextTab => app.hatch_click(Hit::Next),
                    Command::PreviousTab => app.hatch_click(Hit::Previous),
                    Command::Quit | Command::NewWindow | Command::NewPrivateWindow => app.application_command(command),
                    _ => { app.in_hatch(|a| a.application_command(command)); }
                }
            }
            Self::Main => app.application_command(command),
        }
    }
}

pub struct Item { pub group: &'static str, pub label: &'static str, pub command: Command, pub key: Option<&'static str> }
macro_rules! item { ($group:literal,$label:literal,$command:ident,$key:expr) => { Item{group:$group,label:$label,command:Command::$command,key:$key} }; }
pub const ITEMS: &[Item] = &[
    item!("nus","Settings…",Settings,Some("CmdOrCtrl+Comma")),
    item!("nus","Quit nus",Quit,Some("CmdOrCtrl+KeyQ")),
    item!("File","New Tab",NewTab,Some("CmdOrCtrl+KeyT")),
    item!("File","New Shell",NewShell,None),
    item!("File","New Window",NewWindow,Some("CmdOrCtrl+KeyN")),
    item!("File","New Incognito Window",NewPrivateWindow,Some("CmdOrCtrl+Shift+KeyN")),
    item!("File","Close Tab",CloseTab,Some("CmdOrCtrl+KeyW")),
    item!("File","Close Window",CloseWindow,Some("CmdOrCtrl+Shift+KeyW")),
    item!("File","Reopen Closed Tab",Reopen,Some("CmdOrCtrl+Shift+KeyT")),
    item!("Edit","Undo",Undo,Some("CmdOrCtrl+KeyZ")),
    item!("Edit","Redo",Redo,Some("CmdOrCtrl+Shift+KeyZ")),
    item!("Edit","Cut",Cut,Some("CmdOrCtrl+KeyX")),
    item!("Edit","Copy",Copy,Some("CmdOrCtrl+KeyC")),
    item!("Edit","Paste",Paste,Some("CmdOrCtrl+KeyV")),
    item!("Edit","Select All",SelectAll,Some("CmdOrCtrl+KeyA")),
    item!("Edit","Find…",Find,Some("CmdOrCtrl+KeyF")),
    item!("View","Zoom In",ZoomIn,Some("CmdOrCtrl+Equal")),
    item!("View","Zoom Out",ZoomOut,Some("CmdOrCtrl+Minus")),
    item!("View","Reset Zoom",ZoomReset,Some("CmdOrCtrl+Digit0")),
    item!("View","Home",Home,None),
    item!("View","Downloads",Downloads,None),
    item!("View","Command Palette…",Palette,Some("CmdOrCtrl+KeyK")),
    item!("View","Show / Hide Sidebar",Sidebar,None),
    item!("View","Reload Page",Reload,Some("CmdOrCtrl+KeyR")),
    item!("View","Hard Reload",HardReload,Some("CmdOrCtrl+Shift+KeyR")),
    item!("View","Toggle Full Screen",Fullscreen,None),
    item!("View","Split Pane",Split,None),
    item!("View","Shell History",History,None),
    item!("View","Developer Tools",Devtools,None),
    item!("Window","Show / Hide Hatch",Hatch,None),
    item!("Window","Minimize",Minimize,Some("CmdOrCtrl+KeyM")),
    item!("Window","Next Tab",NextTab,None),
    item!("Window","Previous Tab",PreviousTab,None),
    item!("Help","Welcome to nus",Welcome,None),
    item!("Help","Report a Bug…",ReportBug,None),
    item!("Help","Request a Feature…",RequestFeature,None),
];

/// The window chords: the File and Window menu's ⌘ keys and Settings.
/// Edit's chords stay with whatever has focus (a page, DevTools).
const WINDOW_CHORDS: &[Command] = &[Command::Settings, Command::NewTab, Command::NewWindow, Command::NewPrivateWindow, Command::CloseTab, Command::CloseWindow, Command::Reopen, Command::Minimize];

/// The command a ⌘ chord names: `key` as the menu spells it
/// ("CmdOrCtrl+Shift+KeyT"), against the character and Shift pressed.
fn chord(key: &str, ch: &str, shift: bool) -> bool {
    let mut parts = key.split('+');
    let Some(last) = parts.next_back() else { return false };
    let wants_shift = key.contains("+Shift+");
    let named = match last { "Comma" => ",", "Equal" => "=", "Minus" => "-", _ => last.strip_prefix("Key").or_else(|| last.strip_prefix("Digit")).unwrap_or(last) };
    wants_shift == shift && named.eq_ignore_ascii_case(ch)
}

pub fn window_chord(ch: &str, shift: bool) -> Option<Command> {
    ITEMS.iter().filter(|i| WINDOW_CHORDS.contains(&i.command)).find(|i| i.key.is_some_and(|k| chord(k, ch, shift))).map(|i| i.command)
}

// A WKWebView in element fullscreen has its own key window. The AppKit
// monitor cannot borrow the event loop's apps. Hold a weak reference and
// recheck the actual window on key-down, including during Space transitions.
#[cfg(target_os = "macos")]
thread_local! {
    static FULLSCREEN_PAGE: std::cell::RefCell<std::rc::Weak<std::cell::RefCell<crate::browser::Shared>>>
        = const { std::cell::RefCell::new(std::rc::Weak::new()) };
}

#[cfg(target_os = "macos")]
fn fullscreen_key_page(page: &crate::browser::SharedRef) -> bool {
    page.try_borrow().is_ok_and(|p| p.native.as_ref().is_some_and(|n| n.owns_fullscreen_key_window()))
}

#[cfg(target_os = "macos")]
pub(crate) fn fullscreen_owner(apps: &[App]) -> Option<usize> {
    apps.iter().position(|app| [false, true].into_iter().any(|right| {
        let Some(web) = app.web_pane_ref(app.active, right) else { return false };
        let page = &web.tab.shared;
        if !fullscreen_key_page(page) { return false; }
        FULLSCREEN_PAGE.with(|slot| slot.replace(std::rc::Rc::downgrade(page)));
        true
    }))
}

/// AppKit offers a ⌘ chord to the key window's views and the main menu
/// before the window sees it, and on the way nus's window chords were
/// lost: ⌘T and the rest worked from the menu bar only. A local monitor
/// sees each key-down first. Over a nus window, a window chord runs the
/// command its menu item runs; every other key goes on as before.
#[cfg(target_os = "macos")]
pub fn watch_window_chords(proxy: winit::event_loop::EventLoopProxy<crate::UserEvent>) {
    use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventModifierFlags};
    use std::ptr::NonNull;
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else { return };
    let block = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor a live event.
        let ev = unsafe { event.as_ref() };
        let flags = ev.modifierFlags();
        let held = flags & (NSEventModifierFlags::Command | NSEventModifierFlags::Option | NSEventModifierFlags::Control);
        if held == NSEventModifierFlags::Command && !ev.isARepeat() {
            let ch = ev.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
            if let Some(command) = window_chord(&ch, flags.contains(NSEventModifierFlags::Shift)) {
                let ours = NSApplication::sharedApplication(mtm).keyWindow().is_some_and(|w| w.class().name().to_bytes().starts_with(b"Winit"));
                let player = !ours && command == Command::NewTab && FULLSCREEN_PAGE.with(|slot| {
                    slot.borrow().upgrade().as_ref().is_some_and(fullscreen_key_page)
                });
                if ours || player {
                    let _ = proxy.send_event(crate::UserEvent::ApplicationCommand(command));
                    return std::ptr::null_mut();
                }
            }
        }
        event.as_ptr()
    });
    // SAFETY: the block returns the event it was given, or null to swallow it.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block) };
    // The monitor lives as long as the process.
    std::mem::forget(monitor);
}

pub fn from_id(id: &str) -> Option<Command> { id.strip_prefix("nus-app-")?.parse::<usize>().ok().and_then(|i|ITEMS.get(i)).map(|i|i.command) }

#[cfg(any(windows,target_os="macos"))]
pub struct NativeMenu { menu: tray_icon::menu::Menu, items: Vec<tray_icon::menu::MenuItem> }
#[cfg(not(any(windows,target_os="macos")))]
pub struct NativeMenu;

impl NativeMenu {
    pub fn new(proxy: winit::event_loop::EventLoopProxy<crate::UserEvent>) -> Self {
        #[cfg(any(windows,target_os="macos"))] {
            use tray_icon::menu::{Menu, Submenu, MenuItem, MenuEvent, PredefinedMenuItem};
            // muda has one process-wide handler shared with the status icon.
            MenuEvent::set_event_handler(Some(move |event:MenuEvent| {
                let action = if let Some(command)=from_id(&event.id.0) { crate::UserEvent::ApplicationCommand(command) } else {
                    match event.id.0.as_str() { "nus-drawer"=>crate::UserEvent::MenuDrawer(None), "hatch-show"=>crate::UserEvent::Hatch, "hatch-main"=>crate::UserEvent::HatchMain, "hatch-quit"=>crate::UserEvent::HatchQuit, _=>return }
                };
                let _=proxy.send_event(action);
            }));
            let menu=Menu::new(); let mut items=Vec::new();
            #[cfg(target_os="macos")] menu.init_for_nsapp();
            for group in ["nus","File","Edit","View","Window","Help"] {
                let submenu=Submenu::new(group,true);
                #[cfg(target_os="macos")]
                if group=="nus" { let _=submenu.append(&PredefinedMenuItem::about(Some("About nus"),None)); let _=submenu.append(&PredefinedMenuItem::separator()); }
                for (i,item) in ITEMS.iter().enumerate().filter(|(_,item)|item.group==group) {
                    // Shell shortcuts on Windows/Linux use Ctrl+Shift; native
                    // menus must not take Ctrl+C away from terminal programs.
                    let key=if cfg!(target_os="macos") {item.key.and_then(|s|s.parse().ok())} else {None};
                    if matches!(item.command,Command::Quit) {
                        #[cfg(target_os="macos")] {
                            let _=submenu.append(&PredefinedMenuItem::separator());
                            let _=submenu.append(&PredefinedMenuItem::services(Some("Services")));
                            let _=submenu.append(&PredefinedMenuItem::hide(Some("Hide nus")));
                            let _=submenu.append(&PredefinedMenuItem::hide_others(None));
                            let _=submenu.append(&PredefinedMenuItem::show_all(None));
                        }
                        let _=submenu.append(&PredefinedMenuItem::separator());
                    }
                    let native=MenuItem::with_id(format!("nus-app-{i}"),item.label,true,key);
                    let _=submenu.append(&native); items.push(native);
                }
                let _=menu.append(&submenu);
                #[cfg(target_os="macos")] {
                    if group=="Window" {submenu.set_as_windows_menu_for_nsapp();}
                    if group=="Help" {submenu.set_as_help_menu_for_nsapp();}
                }
            }
            Self{menu,items}
        }
        #[cfg(not(any(windows,target_os="macos")))] { let _=proxy; Self }
    }
    pub fn attach(&self, window: &winit::window::Window) {
        #[cfg(windows)] {
            use winit::raw_window_handle::{HasWindowHandle,RawWindowHandle};
            if let Ok(handle)=window.window_handle() {if let RawWindowHandle::Win32(h)=handle.as_raw(){let _=unsafe{self.menu.init_for_hwnd(h.hwnd.get())};}}
        }
        let _=window;
    }
    pub fn refresh(&self, app: &App, target: Target) {
        #[cfg(any(windows,target_os="macos"))]
        for (native,item) in self.items.iter().zip(ITEMS) { native.set_enabled(target.enabled(app, item.command)); }
        let _=(app, target);
    }
    pub fn activate_for_check(&self, command:Command) {
        #[cfg(target_os="macos")] {
            use objc2::{msg_send, runtime::AnyObject};
            use tray_icon::menu::ContextMenu;
            let item=ITEMS.iter().position(|i|i.command==command).unwrap();
            let group=ITEMS[item].group;
            let top=["nus","File","Edit","View","Window","Help"].iter().position(|g|*g==group).unwrap();
            let mut index=ITEMS[..item].iter().filter(|i|i.group==group).count();
            if group=="nus" {index+=2; if command==Command::Quit {index+=6;}}
            unsafe {
                let menu=self.menu.ns_menu() as *mut AnyObject;
                let app:*mut AnyObject=msg_send![objc2::class!(NSApplication), sharedApplication];
                let installed:*mut AnyObject=msg_send![app, mainMenu];
                assert_eq!(installed,menu,"nus menu must be installed on NSApplication");
                let parent:*mut AnyObject=msg_send![menu, itemAtIndex:top as isize];
                let submenu:*mut AnyObject=msg_send![parent, submenu];
                let _:()=msg_send![submenu, performActionForItemAtIndex:index as isize];
            }
        }
        #[cfg(not(target_os="macos"))] {let _=command;}
    }
    pub fn labels(&self) -> Vec<String> {
        #[cfg(any(windows,target_os="macos"))] { use tray_icon::menu::MenuItemKind; self.menu.items().iter().filter_map(|i|if let MenuItemKind::Submenu(s)=i{Some(s.text())}else{None}).collect() }
        #[cfg(not(any(windows,target_os="macos")))] { ["nus","File","Edit","View","Window","Help"].map(String::from).to_vec() }
    }
}

impl App {
    pub(crate) fn command_enabled(&self, command:Command)->bool {
        if crate::private::enabled() && matches!(command, Command::Settings | Command::NewShell | Command::History | Command::Hatch) { return false; }
        if self.me_card.open && !self.hatch.as_ref().is_some_and(|h| h.window.has_focus()) {
            return match command {
                Command::Quit | Command::Minimize | Command::CloseWindow => true,
                Command::Paste => self.me_card.typing(),
                Command::Cut | Command::Copy | Command::SelectAll => self.me_card.typing() && !self.me_card.input.is_empty(),
                _ => false,
            };
        }
        let index=if self.hatch.as_ref().is_some_and(|h|h.window.has_focus()) {self.hatch_tab().unwrap_or(self.active)} else {self.active};
        let pane=self.settings_view.as_ref().or_else(|| self.tabs.get(index).map(|t|t.focused_ref()));
        let field=self.palette.is_some() || self.board_editing() || matches!(pane,Some(Pane::Home(_)));
        match command {
            Command::Reload|Command::HardReload|Command::Devtools=>matches!(pane,Some(Pane::Web(_))),
            Command::History=>matches!(pane,Some(Pane::Term(_))),
            Command::Undo|Command::Redo=>!field && matches!(pane,Some(Pane::Editor(_)|Pane::Web(_))),
            Command::Cut=>field || matches!(pane,Some(Pane::Editor(_)|Pane::Web(_))),
            Command::SelectAll=>self.palette.is_none() && matches!(pane,Some(Pane::Home(h)) if !h.library && !h.input.is_empty()) || !field && matches!(pane,Some(Pane::Editor(_)|Pane::Web(_))),
            Command::Find=>matches!(pane,Some(Pane::Term(_)|Pane::Web(_)|Pane::Editor(_)|Pane::Settings(_))),
            Command::Reopen=>!self.closed.is_empty(),
            Command::NextTab|Command::PreviousTab=>self.tabs.iter().filter(|t|!t.hatch).count()>1,
            _=>true,
        }
    }

    pub(crate) fn application_command(&mut self, command:Command) {
        if !self.command_enabled(command) {return;}
        use Command::*;
        match command {
            Settings=>self.open_settings(), Quit=>{let _=self.proxy.send_event(crate::UserEvent::HatchQuit);},
            NewTab=>self.open_start_page(false), NewShell=>self.run(Action::NewTerminal(self.behavior.default_profile)),
            NewWindow=>self.run(Action::NewWindow), CloseTab=>if self.settings_view.is_some() {self.close_settings()} else {self.run(Action::CloseTab)}, CloseWindow=>{let _=self.proxy.send_event(crate::UserEvent::WindowControl(self.window.id(),0));}, Reopen=>self.run(Action::Reopen),
            NewPrivateWindow=>self.run(Action::NewPrivateWindow),
            ReportBug=>self.run(Action::Report(crate::support::Kind::Bug)),
            RequestFeature=>self.run(Action::Report(crate::support::Kind::Feature)),
            ZoomIn=>self.zoom_focused(1), ZoomOut=>self.zoom_focused(-1), ZoomReset=>self.zoom_focused(0),
            Home=>self.run(Action::Home), Downloads=>self.run(Action::Downloads), Palette=>self.open_palette(PaletteMode::Go),
            Sidebar=>self.run(Action::ToggleSidebar), Fullscreen=>self.toggle_fullscreen(), Split=>self.run(Action::ToggleSplit),
            History=>self.toggle_timeline(), Devtools=>self.toggle_devtools(), Hatch=>self.toggle_hatch(),
            Minimize=>self.window.set_minimized(true), Welcome=>self.run(Action::Welcome),
            Reload=>self.reload_page(false), HardReload=>self.reload_page(true),
            NextTab|PreviousTab=>{
                let ids:Vec<_>=self.tabs.iter().enumerate().filter(|(_,t)|!t.hatch).map(|(i,_)|i).collect();
                if let Some(i)=ids.iter().position(|i|*i==self.active) {self.activate(ids[(i+if command==NextTab{1}else{ids.len()-1})%ids.len()]);}
            }
            Undo|Redo|Cut|Copy|Paste|SelectAll|Find=>self.menu_edit(command),
        }
        self.dirty=true;
    }

    pub(crate) fn little_command(&mut self, command: Command) {
        use Command::*;
        let Some(little) = self.little.as_ref() else { return };
        if !Target::Little.enabled(self, command) { return; }
        let tab = &little.pane.tab;
        match command {
            CloseTab | CloseWindow => self.close_little(),
            Minimize => little.window.set_minimized(true),
            Reload => tab.reload(),
            HardReload => tab.reload_ignore_cache(),
            ZoomIn | ZoomOut | ZoomReset => {
                let step = match command { ZoomIn => 1, ZoomOut => -1, _ => 0 };
                let percent = crate::zoom::next(tab.zoom_percent(), step, crate::sites::default_zoom(), 25, 500);
                tab.zoom_to(percent, self.motion.dur(160.0));
            }
            Undo | Redo | Cut | Copy | Paste | SelectAll => edit_page(tab, command),
            _ => {}
        }
    }

    fn menu_edit(&mut self, command:Command) {
        use Command::*;
        // CEF's off-screen view is not AppKit's first responder. Native Edit
        // items must address its actual focused frame (including iframes),
        // unless a field nus draws over the page has the keyboard: its
        // address being edited, the find bar, a page's own question. Those
        // get the chord as a key (below). ⌘C/⌘V in the address used to copy
        // from and paste into the page instead.
        let field_has_keys = self.me_card.open || self.board_focused() || self.settings_view.is_some() || self.address.is_some() || self.find_bar.as_ref().is_some_and(|b| b.focused) || self.page_dialog_up();
        if self.palette.is_none() && command!=Find && !field_has_keys {
            if let Some(Pane::Web(w))=self.tabs.get(self.active).map(|t|t.focused_ref()) {
                let target=if w.focus_devtools{w.devtools.as_ref().unwrap_or(&w.tab)}else{&w.tab};
                edit_page(target, command);
                return;
            }
        }
        let (code,text)=match command {Undo|Redo=>(KeyCode::KeyZ,"z"),Cut=>(KeyCode::KeyX,"x"),Copy=>(KeyCode::KeyC,"c"),Paste=>(KeyCode::KeyV,"v"),SelectAll=>(KeyCode::KeyA,"a"),Find=>(KeyCode::KeyF,"f"),_=>return};
        let saved=self.mods;
        let terminal=matches!(self.tabs.get(self.active).map(|t|t.focused_ref()),Some(Pane::Term(_)));
        self.mods=if cfg!(target_os="macos") {ModifiersState::SUPER} else {ModifiersState::CONTROL};
        if command==Redo || (terminal&&!self.me_card.open&&!cfg!(target_os="macos")) {self.mods|=ModifiersState::SHIFT;}
        let ev=KeyIn{physical_key:PhysicalKey::Code(code),logical_key:Key::Character(text.into()),text:None,state:winit::event::ElementState::Pressed,repeat:false};
        // Editors need their standard editing chord before global app chords.
        if !(!self.me_card.open && !self.board_focused() && self.settings_view.is_none() && self.palette.is_none() && self.editor_key(&ev)) {self.key_in(&ev);}
        self.mods=saved;
    }
}

fn edit_page(tab: &crate::browser::BrowserTab, command: Command) {
    use Command::*;
    {
        let s = tab.shared.borrow();
        if s.dialog.is_some() { return; }
        if let Some(native) = &s.native {
            if native.visible_at_home() { native.edit(command); }
            return;
        }
    }
    if let Some(frame) = tab.browser.as_ref().and_then(|b| b.focused_frame().or_else(|| b.main_frame())) {
        match command {
            Undo => frame.undo(), Redo => frame.redo(), Cut => frame.cut(),
            Copy => frame.copy(), Paste => frame.paste(), SelectAll => frame.select_all(), _ => {}
        }
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test]
    fn floating_window_commands_never_fall_through_to_a_main_tab() {
        use Command::*;
        for item in ITEMS {
            assert_eq!(Target::Pip.accepts(item.command), matches!(item.command, Quit | CloseTab | CloseWindow));
        }
        for command in [Reload, HardReload, Copy, Paste, SelectAll, CloseWindow] {
            assert!(Target::Little.accepts(command));
        }
        assert!(!Target::Little.accepts(NextTab));
    }
    #[test] fn every_menu_item_has_a_unique_round_tripping_command() {
        for (i,item) in ITEMS.iter().enumerate(){assert_eq!(from_id(&format!("nus-app-{i}")),Some(item.command));assert_eq!(ITEMS.iter().filter(|v|v.command==item.command).count(),1);}
        assert_eq!(from_id("hatch-show"),None);assert_eq!(from_id("nus-app-999999"),None);
    }
    #[test] fn window_chords_name_their_commands() {
        assert_eq!(window_chord("t",false),Some(Command::NewTab));
        assert_eq!(window_chord("T",true),Some(Command::Reopen));
        assert_eq!(window_chord("n",false),Some(Command::NewWindow));
        assert_eq!(window_chord("N",true),Some(Command::NewPrivateWindow));
        assert_eq!(window_chord("w",false),Some(Command::CloseTab));
        assert_eq!(window_chord("W",true),Some(Command::CloseWindow));
        assert_eq!(window_chord(",",false),Some(Command::Settings));
        assert_eq!(window_chord("m",false),Some(Command::Minimize));
        // Edit's chords and the rest stay with whatever has focus.
        for ch in ["c","v","a","z","f","r","k"] { assert_eq!(window_chord(ch,false),None,"{ch}"); }
        #[cfg(any(windows,target_os="macos"))]
        for item in ITEMS {if let Some(key)=item.key{assert!(key.parse::<tray_icon::menu::accelerator::Accelerator>().is_ok(),"{key}");}}
    }
}
