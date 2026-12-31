//! Settings temporarily yields the scene to the actual workspace. Only the
//! renderer sees Settings as absent. The overlay keeps its state and input.
use crate::app::{App, KeyIn};
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key, NamedKey, PhysicalKey};

#[derive(Clone, Copy, PartialEq)]
pub enum Preview {
    Pointer,
    Keyboard(PhysicalKey),
    Accessible,
}

impl App {
    pub(crate) fn preview_key(&mut self, ev: &KeyIn) -> bool {
        let Some(preview) = self.settings_preview else {
            return false;
        };
        if (ev.state == ElementState::Released && preview == Preview::Keyboard(ev.physical_key))
            || (ev.state == ElementState::Pressed
                && matches!(ev.logical_key, Key::Named(NamedKey::Escape)))
        {
            self.settings_preview = None;
            self.dirty = true;
        }
        true
    }

    pub(crate) fn preview_mouse(&mut self, button: MouseButton, state: ElementState) -> bool {
        let Some(preview) = self.settings_preview else {
            return false;
        };
        if button == MouseButton::Left && state == ElementState::Released {
            self.caret_dragging = false;
            if self.settings_drag.take().is_some() {
                self.save_prefs();
            }
            if !matches!(preview, Preview::Keyboard(_)) {
                self.settings_preview = None;
                self.dirty = true;
            }
        }
        true
    }
}
