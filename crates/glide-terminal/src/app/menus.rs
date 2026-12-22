use std::time::Instant;

use glide_sdk::anim::Reveal;
use glide_sdk::theme::motion;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::operation;
use iced::{Point, Task};

use super::{App, Message};
use crate::i18n::Key as Text;

#[derive(Debug, Clone, PartialEq)]
pub enum MenuKind {
    Options,
    Window,
    Context(Option<String>),
    Profiles,
}

#[derive(Debug, Clone)]
pub struct Menu {
    pub kind: MenuKind,
    pub at: Point,
    pub opened: Instant,
    pub selected: Option<usize>,
    pub reveal: Reveal,
}

impl Menu {
    pub(super) fn new(kind: MenuKind, at: Point, selected: Option<usize>) -> Self {
        let mut reveal = Reveal::closed().with_ease(motion::ease_out);
        reveal.open(motion::t2());
        Self { kind, at, opened: Instant::now(), selected, reveal }
    }
}

impl App {
    pub(super) fn toggle_menu(&mut self, kind: MenuKind, at: Point) {
        if self.menu.as_ref().is_some_and(|menu| menu.kind == kind) {
            if self.menu_open() {
                self.dismiss_menu();
            } else if let Some(menu) = &mut self.menu {
                menu.reveal.open(motion::t2());
                menu.reveal = menu.reveal.with_ease(motion::ease_out);
            }
        } else {
            let at = self.menu.as_ref().filter(|menu| menu.kind == MenuKind::Options).map_or(at, |menu| menu.at);
            self.menu = Some(Menu::new(kind, at, Some(0)));
        }
    }

    pub(super) fn menu_open(&self) -> bool {
        self.menu.as_ref().is_some_and(|menu| menu.reveal.is_open())
    }

    pub(super) fn dismiss_menu(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.reveal.close(motion::t2());
            menu.reveal = menu.reveal.with_ease(motion::ease_io);
        }
    }

    pub(super) fn menu_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        let menu = self.menu.as_ref()?;
        let actions = crate::chrome::menu_actions(self, &menu.kind);
        if actions.is_empty() {
            return None;
        }
        let columns = if menu.kind == MenuKind::Profiles { 3 } else { 1 };
        let next = match key {
            Key::Named(Named::ArrowDown) => Some(columns),
            Key::Named(Named::ArrowUp) => Some(-columns),
            Key::Named(Named::ArrowRight) if columns > 1 => Some(1),
            Key::Named(Named::ArrowLeft) if columns > 1 => Some(-1),
            Key::Named(Named::Tab) => Some(if modifiers.shift() { -1 } else { 1 }),
            Key::Named(Named::Home) => {
                self.menu.as_mut()?.selected = Some(0);
                return Some(operation::snap_to(
                    glide_sdk::menu::SCROLL,
                    iced::widget::scrollable::RelativeOffset { x: 0.0, y: 0.0 },
                ));
            }
            Key::Named(Named::End) => {
                self.menu.as_mut()?.selected = Some(actions.len() - 1);
                return Some(operation::snap_to(
                    glide_sdk::menu::SCROLL,
                    iced::widget::scrollable::RelativeOffset { x: 0.0, y: 1.0 },
                ));
            }
            Key::Named(Named::Enter | Named::Space) => {
                let selected = menu.selected.unwrap_or(0).min(actions.len() - 1);
                return Some(match actions[selected].clone() {
                    window @ Message::Window(_) => {
                        self.dismiss_menu();
                        Task::done(window)
                    }
                    action => self.update(action),
                });
            }
            _ => None,
        };
        if let Some(step) = next {
            let selected = menu.selected.map_or(if step < 0 { actions.len() - 1 } else { 0 }, |selected| {
                (selected as isize + step).rem_euclid(actions.len() as isize) as usize
            });
            self.menu.as_mut()?.selected = Some(selected);
            return Some(operation::snap_to(
                glide_sdk::menu::SCROLL,
                iced::widget::scrollable::RelativeOffset {
                    x: 0.0,
                    y: selected as f32 / actions.len().saturating_sub(1).max(1) as f32,
                },
            ));
        }
        None
    }

    pub(super) fn offer_shortcuts(&mut self, shell: &mut glide_sdk::Shell<Message>) {
        if std::mem::take(&mut self.shortcuts_asked) {
            shell.dialog(
                glide_sdk::Dialog::new(Text::Shortcuts.text(self.lang), Text::ShortcutsBody.text(self.lang))
                    .cancel(Text::Done.text(self.lang)),
            );
        }
    }
}
