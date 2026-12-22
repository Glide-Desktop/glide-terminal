use std::time::Instant;

use alacritty_terminal::grid::Scroll;
use iced::Task;
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key};

use super::commands::shortcut;
use super::{App, Command, Message, Scope};
use crate::input;
use crate::marks;

impl App {
    pub(super) fn on_key(&mut self, event: &keyboard::Event, captured: bool) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modified_key, physical_key, modifiers, text, .. } = event else {
            if let keyboard::Event::ModifiersChanged(modifiers) = event {
                self.modifiers = *modifiers;
            }
            return Task::none();
        };
        self.modifiers = *modifiers;
        let escape = matches!(key, Key::Named(Named::Escape));
        if let Some(confirm) = &self.confirm {
            let accepted = confirm.accept_focused;
            return match key {
                Key::Named(Named::Escape) => self.update(Message::Confirm(false)),
                Key::Named(Named::Enter | Named::Space) => self.update(Message::Confirm(accepted)),
                Key::Named(Named::Tab | Named::ArrowLeft | Named::ArrowRight) => {
                    if let Some(confirm) = &mut self.confirm {
                        confirm.accept_focused = !accepted;
                    }
                    Task::none()
                }
                _ => Task::none(),
            };
        }
        if escape && self.menu_open() {
            self.dismiss_menu();
            return Task::none();
        }
        if captured {
            if escape && self.find.is_some() {
                self.find = None;
            }
            return Task::none();
        }
        if self.hint_mode.is_some() {
            return self.hint_key(key, *physical_key, modifiers.shift());
        }
        if self.menu_open()
            && let Some(task) = self.menu_key(key, *modifiers)
        {
            return task;
        }
        if let Some(command) = shortcut(key, *physical_key, *modifiers).filter(|command| {
            self.find.is_some()
                || !matches!(key, Key::Named(Named::F3))
                || !matches!(command, Command::FindUp | Command::FindDown)
        }) {
            return self.command(command);
        }
        if self.menu_open() {
            self.dismiss_menu();
            return Task::none();
        }
        let mark_prompts = self.prefs.mark_prompts;
        let alt_is_meta = self.prefs.alt_sends_escape;
        self.typed = Instant::now();
        let Some(pane) = self.focused() else { return Task::none() };
        let id = pane.id;
        let enter = matches!(key, Key::Named(Named::Enter));
        if pane.exit.is_some() {
            return if enter { self.close(Scope::Pane(id)) } else { Task::none() };
        }
        let mut term = pane.term.lock();
        let mode = *term.mode();
        let encoded_key = if modifiers.control() { key } else { modified_key };
        if let Some(bytes) = input::encode(encoded_key, *physical_key, *modifiers, text.as_deref(), mode, alt_is_meta) {
            let prompt = (mark_prompts && enter).then(|| marks::prompt(&mut term)).flatten();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
            drop(term);
            pane.write(bytes);
            if let Some(prompt) = prompt {
                self.prompts.insert(id, prompt);
            }
        }
        Task::none()
    }
}
