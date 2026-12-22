use std::path::PathBuf;

use iced::keyboard::key::Named;
use iced::keyboard::{self, Key};
use iced::{Task, clipboard};

use super::opening::{open_detached, reveal_or_open};
use super::{App, Message, home, local_uri_path};
use crate::session::PaneId;
use crate::{hints, input};

pub struct HintMode {
    pub pane: PaneId,
    pub items: Vec<hints::Hint>,
    pub typed: String,
}

impl App {
    pub(super) fn rescan_hints(&mut self, id: PaneId) {
        if self.hint_mode.as_ref().is_none_or(|mode| mode.pane != id) {
            return;
        }
        let items = self.pane(id).map(|pane| hints::scan(&pane.term.lock())).unwrap_or_default();
        match self.hint_mode.as_mut() {
            Some(mode) if !items.is_empty() => {
                let same = mode.items.len() == items.len()
                    && mode.items.iter().zip(&items).all(|(old, new)| old.text == new.text);
                if !same {
                    mode.typed.clear();
                }
                mode.items = items;
            }
            _ => self.hint_mode = None,
        }
    }

    pub(super) fn start_hints(&mut self) {
        if let Some(pane) = self.focused() {
            let items = hints::scan(&pane.term.lock());
            let id = pane.id;
            self.hint_mode = (!items.is_empty()).then(|| HintMode { pane: id, items, typed: String::new() });
        }
    }

    pub(super) fn hint_key(&mut self, key: &Key, physical: keyboard::key::Physical, copy: bool) -> Task<Message> {
        let Some(mode) = &mut self.hint_mode else { return Task::none() };
        match key {
            Key::Named(Named::Escape) => self.hint_mode = None,
            Key::Named(Named::Backspace) => {
                mode.typed.pop();
            }
            _ => {
                let Some(letter) = input::character(key, physical).filter(char::is_ascii_lowercase) else {
                    return Task::none();
                };
                mode.typed.push(letter);
                let mut matching = mode.items.iter().filter(|hint| hint.label.starts_with(&mode.typed));
                match (matching.next().cloned(), matching.next()) {
                    (None, _) => mode.typed.clear(),
                    (Some(hint), None) if hint.label == mode.typed => {
                        let pane = mode.pane;
                        self.hint_mode = None;
                        return self.use_hint(pane, &hint, copy);
                    }
                    _ => {}
                }
            }
        }
        Task::none()
    }

    fn use_hint(&self, pane: PaneId, hint: &hints::Hint, copy: bool) -> Task<Message> {
        if copy {
            return clipboard::write(hint.text.clone());
        }
        let cwd = self.pane(pane).and_then(|pane| pane.directory.clone());
        let target = hints::target(hint, home().as_deref(), cwd.as_deref());
        if target.starts_with('/') {
            reveal_or_open(PathBuf::from(target));
        } else if let Some(path) = local_uri_path(&target) {
            reveal_or_open(path);
        } else if hints::openable(&target) {
            open_detached("xdg-open", &[&target]);
        }
        Task::none()
    }
}
