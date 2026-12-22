use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::Direction;
use glide_sdk::window::Action as WindowAction;
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::pane_grid;
use iced::{Point, Task, clipboard};

use super::{App, MenuKind, Message, Scope};
use crate::input;
use crate::marks::{self, Mark};
use crate::profile::Profile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    NewWindow,
    NewTab,
    ManPage,
    SplitDown,
    SplitRight,
    ClosePane,
    CloseTab(usize),
    CloseWindow,
    NextTab,
    PreviousTab,
    SelectTab(usize),
    MoveTab(isize),
    FocusPane(pane_grid::Direction),
    Copy,
    Paste,
    SelectAll,
    Find,
    FindUp,
    FindDown,
    UseSelectionForFind,
    Hints,
    Export,
    ClearScrollback,
    Reset,
    Mark(Mark),
    Jump(Direction, bool),
    Bigger,
    Smaller,
    ActualSize,
    FullScreen,
    ScrollPage(bool),
    ScrollEdge(bool),
    Options,
    Profiles,
    SetProfile(Profile),
    MakeDefault,
    Shortcuts,
}

impl App {
    pub(super) fn command(&mut self, command: Command) -> Task<Message> {
        if !matches!(command, Command::Profiles | Command::Options | Command::SetProfile(_)) {
            self.dismiss_menu();
        }
        match command {
            Command::NewWindow => self.open_window(),
            Command::NewTab => {
                let launch = self.here();
                self.open_tab(&launch);
            }
            Command::ManPage => self.open_man_page(),
            Command::SplitDown => self.split(pane_grid::Axis::Horizontal),
            Command::SplitRight => self.split(pane_grid::Axis::Vertical),
            Command::ClosePane => {
                if let Some(pane) = self.focused() {
                    return self.request_close(Scope::Pane(pane.id));
                }
            }
            Command::CloseTab(index) => {
                if let Some(tab) = self.tabs.get(index) {
                    return self.request_close(Scope::Tab(tab.id));
                }
            }
            Command::CloseWindow => return self.request_close(Scope::Window),
            Command::NextTab if !self.tabs.is_empty() => self.select((self.active + 1) % self.tabs.len()),
            Command::PreviousTab if !self.tabs.is_empty() => {
                self.select((self.active + self.tabs.len() - 1) % self.tabs.len());
            }
            Command::SelectTab(index) => self.select(index),
            Command::MoveTab(step) => self.move_tab(self.active, self.active.saturating_add_signed(step)),
            Command::FocusPane(direction) => {
                if let Some(tab) = self.tab_mut()
                    && let Some(next) = tab.panes.adjacent(tab.focus, direction)
                {
                    tab.focus = next;
                }
            }
            Command::Copy
            | Command::Paste
            | Command::SelectAll
            | Command::Find
            | Command::FindUp
            | Command::FindDown
            | Command::UseSelectionForFind
            | Command::ClearScrollback
            | Command::Reset
            | Command::Mark(_)
            | Command::Jump(..)
            | Command::Hints
            | Command::Export => return self.edit(command),
            _ => return self.adjust(command),
        }
        Task::none()
    }

    fn edit(&mut self, command: Command) -> Task<Message> {
        match command {
            Command::Copy => {
                if let Some(text) = self.focused().and_then(|pane| pane.term.lock().selection_to_string()) {
                    return clipboard::write(text);
                }
            }
            Command::Paste => return clipboard::read().map(Message::Pasted),
            Command::SelectAll => self.select_all(),
            Command::Find => return self.open_find(),
            Command::FindUp | Command::FindDown if self.find.is_some() => {
                return self.find_step(if command == Command::FindUp { Direction::Left } else { Direction::Right });
            }
            Command::FindUp | Command::FindDown => return self.command(Command::Find),
            Command::UseSelectionForFind => return self.find_selection(),
            Command::ClearScrollback => self.clear_scrollback(),
            Command::Reset => self.reset(),
            Command::Export => return self.export(),
            Command::Hints => self.start_hints(),
            Command::Mark(mark) => {
                if let Some(pane) = self.focused() {
                    marks::toggle(&mut pane.term.lock(), mark);
                }
            }
            Command::Jump(direction, bookmarks) => self.jump(direction, bookmarks),
            _ => {}
        }
        Task::none()
    }

    fn adjust(&mut self, command: Command) -> Task<Message> {
        match command {
            Command::Bigger => self.zoom = (self.zoom + 1.0).min(48.0 - self.prefs.font_size),
            Command::Smaller => self.zoom = (self.zoom - 1.0).max(6.0 - self.prefs.font_size),
            Command::ActualSize => self.zoom = 0.0,
            Command::FullScreen => return Task::done(Message::Window(WindowAction::ToggleFullscreen)),
            Command::ScrollPage(up) | Command::ScrollEdge(up) => {
                let scroll = match (command, up) {
                    (Command::ScrollPage(_), true) => Scroll::PageUp,
                    (Command::ScrollPage(_), false) => Scroll::PageDown,
                    (_, true) => Scroll::Top,
                    (_, false) => Scroll::Bottom,
                };
                if let Some(pane) = self.focused() {
                    pane.term.lock().scroll_display(scroll);
                }
            }
            Command::Options => self.toggle_menu(MenuKind::Options, Point::new(self.window.size.width - 44.0, 40.0)),
            Command::Profiles => self.toggle_menu(MenuKind::Profiles, Point::new(self.window.size.width - 44.0, 40.0)),
            Command::SetProfile(profile) => {
                if let Some(tab) = self.tab_mut() {
                    tab.profile = profile;
                }
            }
            Command::MakeDefault => return self.make_default(),
            Command::Shortcuts => self.shortcuts_asked = self.confirm.is_none() && self.closing_confirm.is_none(),
            _ => {}
        }
        Task::none()
    }
}

pub(super) fn shortcut(key: &Key, physical: keyboard::key::Physical, modifiers: Modifiers) -> Option<Command> {
    let (ctrl, shift, alt) = (modifiers.control(), modifiers.shift(), modifiers.alt());
    if modifiers.logo() {
        return None;
    }
    if let Key::Named(named) = key {
        return Some(match (ctrl, shift, alt, named) {
            (true, false, false, Named::PageDown | Named::Tab) => Command::NextTab,
            (true, false, false, Named::PageUp) | (true, true, false, Named::Tab) => Command::PreviousTab,
            (true, true, false, Named::PageDown) => Command::MoveTab(1),
            (true, true, false, Named::PageUp) => Command::MoveTab(-1),
            (true, true, false, Named::ArrowUp) => Command::Jump(Direction::Left, false),
            (true, true, false, Named::ArrowDown) => Command::Jump(Direction::Right, false),
            (true, true, true, Named::ArrowUp) => Command::Jump(Direction::Left, true),
            (true, true, true, Named::ArrowDown) => Command::Jump(Direction::Right, true),
            (true, false, true, Named::ArrowUp) => Command::FocusPane(pane_grid::Direction::Up),
            (true, false, true, Named::ArrowDown) => Command::FocusPane(pane_grid::Direction::Down),
            (true, false, true, Named::ArrowLeft) => Command::FocusPane(pane_grid::Direction::Left),
            (true, false, true, Named::ArrowRight) => Command::FocusPane(pane_grid::Direction::Right),
            (false, true, false, Named::PageUp) => Command::ScrollPage(true),
            (false, true, false, Named::PageDown) => Command::ScrollPage(false),
            (false, true, false, Named::Home) => Command::ScrollEdge(true),
            (false, true, false, Named::End) => Command::ScrollEdge(false),
            (false, true, false, Named::Insert) => Command::Paste,
            (false, false, false, Named::F3) => Command::FindUp,
            (false, true, false, Named::F3) => Command::FindDown,
            (false, false, false, Named::F11) => Command::FullScreen,
            _ => return None,
        });
    }
    let letter = input::character(key, physical)?;
    Some(match (ctrl, shift, alt, letter) {
        (false, false, true, '1'..='9') => Command::SelectTab(letter as usize - '1' as usize),
        (true, _, false, '=' | '+') => Command::Bigger,
        (true, _, false, '-' | '_') => Command::Smaller,
        (true, false, false, '0') => Command::ActualSize,
        (true, true, false, 'n') => Command::NewWindow,
        (true, true, false, 't') => Command::NewTab,
        (true, true, false, 'w') => Command::ClosePane,
        (true, true, false, 'q') => Command::CloseWindow,
        (true, true, false, 'd') => Command::SplitDown,
        (true, true, false, 'r') => Command::SplitRight,
        (true, true, false, 'c') => Command::Copy,
        (true, true, false, 'v') => Command::Paste,
        (true, true, false, 'a') => Command::SelectAll,
        (true, true, false, 'f') => Command::Find,
        (true, true, false, 'g') => Command::FindUp,
        (true, true, false, 'e') => Command::UseSelectionForFind,
        (true, true, false, 'o') => Command::Hints,
        (true, true, false, 's') => Command::Export,
        (true, true, false, 'k') => Command::ClearScrollback,
        (true, true, false, 'u') => Command::Mark(Mark::Line),
        (true, true, false, 'm') => Command::Mark(Mark::Bookmark),
        (true, true, false, 'i') => Command::Profiles,
        (true, true, false, '/' | '?') => Command::Shortcuts,
        _ => return None,
    })
}

#[must_use]
pub fn shortcut_label(command: Command) -> Option<&'static str> {
    Some(match command {
        Command::NewWindow => "Ctrl+Shift+N",
        Command::NewTab => "Ctrl+Shift+T",
        Command::SplitDown => "Ctrl+Shift+D",
        Command::SplitRight => "Ctrl+Shift+R",
        Command::ClosePane => "Ctrl+Shift+W",
        Command::Copy => "Ctrl+Shift+C",
        Command::Paste => "Ctrl+Shift+V",
        Command::SelectAll => "Ctrl+Shift+A",
        Command::Find => "Ctrl+Shift+F",
        Command::ClearScrollback => "Ctrl+Shift+K",
        Command::Hints => "Ctrl+Shift+O",
        Command::Export => "Ctrl+Shift+S",
        Command::Mark(Mark::Line) => "Ctrl+Shift+U",
        Command::Mark(Mark::Bookmark) => "Ctrl+Shift+M",
        Command::Jump(Direction::Left, false) => "Ctrl+Shift+↑",
        Command::Jump(Direction::Right, false) => "Ctrl+Shift+↓",
        Command::Bigger => "Ctrl++",
        Command::Smaller => "Ctrl+−",
        Command::ActualSize => "Ctrl+0",
        Command::FullScreen => "F11",
        Command::Profiles => "Ctrl+Shift+I",
        Command::Shortcuts => "Ctrl+Shift+?",
        _ => return None,
    })
}
