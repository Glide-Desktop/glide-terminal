use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use alacritty_terminal::event::Event as TermEvent;
use alacritty_terminal::term::ClipboardType;
use glide_sdk::theme::motion;
use glide_sdk::window::Action as WindowAction;
use iced::keyboard;
use iced::widget::pane_grid;
use iced::{Task, clipboard};

use super::{App, Command, Menu, MenuKind, Scope};
use crate::config::Preferences;
use crate::session::{Bus, Feed, PaneId};
use crate::terminal::{Action, Flash};
use crate::{dnd, export, find, sound};

const BELL_GAP: Duration = Duration::from_millis(250);
const SERVICE_WAIT: Duration = Duration::from_secs(3);
const NOTICE: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
pub enum Message {
    Prefs(glide_config::service::Values),
    Remote(crate::service::Request),
    Feed(Feed),
    Terminal(Action),
    Key(keyboard::Event, bool),
    Command(Command),
    PaneClicked(pane_grid::Pane),
    SplitResized(pane_grid::ResizeEvent),
    TabHovered(Option<usize>),
    TabPressed(usize),
    TabMoved(usize, usize),
    FindInput(String),
    FindSubmit,
    FindCase,
    FindClose,
    Found(Option<find::Outcome>),
    Exported(Option<export::Saved>),
    Handles(Option<dnd::Handles>),
    Dropped(dnd::Dropped),
    Pasted(Option<String>),
    Open(String),
    CopyText(String),
    Dismiss,
    Confirm(bool),
    DefaultSaved(Box<Preferences>, Result<(), String>),
    CloseRequested,
    Tick,
    Blink,
    Frame,
    Window(WindowAction),
    HeaderMenu,
    MenuHovered(usize),
}

impl App {
    pub(super) fn connected(&mut self, bus: Bus) -> Task<Message> {
        self.bus = Some(bus);
        for request in std::mem::take(&mut self.pending) {
            self.open_remote(&request);
        }
        if self.tabs.is_empty() && self.awaiting.is_none() {
            let launch = self.launch.clone();
            self.open_tab(&launch);
        }
        Task::none()
    }

    fn on_tick(&mut self) -> Task<Message> {
        for tab in &mut self.tabs {
            for (_, pane) in tab.panes.iter_mut() {
                pane.refresh();
            }
            tab.describe(self.lang);
        }
        self.settle_prompts();
        self.publish_tabs();
        if self.awaiting.is_some_and(|since| since.elapsed() >= SERVICE_WAIT) && self.bus.is_some() {
            self.awaiting = None;
            if self.tabs.is_empty() {
                let launch = self.launch.clone();
                self.open_tab(&launch);
            }
        }
        self.notice.take_if(|(_, at)| at.elapsed() >= NOTICE);
        if self.find.as_ref().is_some_and(|find| {
            find.current.is_none()
                && self.focused().is_some_and(|pane| find.revision != pane.revision.load(Ordering::Acquire))
        }) {
            return self.rebuild_find();
        }
        Task::none()
    }

    pub(super) fn on_window(&mut self, message: &Message) -> Task<Message> {
        match *message {
            Message::Remote(ref request) => self.on_remote(request),
            Message::CloseRequested => self.request_close(Scope::Window),
            Message::Tick => self.on_tick(),
            Message::Blink | Message::Frame => {
                self.flashes.retain(|_, (at, _)| at.elapsed() < motion::t3());
                if let Some(menu) = &mut self.menu {
                    menu.reveal.settle(motion::t2());
                }
                self.menu.take_if(|menu| !menu.reveal.is_open() && !menu.reveal.is_visible(motion::t2()));
                if let Some(confirm) = &mut self.closing_confirm {
                    confirm.reveal.settle(motion::t2());
                }
                self.closing_confirm.take_if(|confirm| !confirm.reveal.is_visible(motion::t2()));
                Task::none()
            }
            Message::Window(WindowAction::ToggleMaximize | WindowAction::Minimize) => {
                self.dismiss_menu();
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub(super) fn on_layout(&mut self, message: Message) {
        match message {
            Message::Handles(handles) => self.handles = handles,
            Message::Dropped(dropped) => self.dropped(dropped),
            Message::Exported(saved) => self.exported(saved),
            Message::PaneClicked(handle) => {
                if let Some(tab) = self.tab_mut() {
                    tab.focus = handle;
                }
            }
            Message::SplitResized(event) => {
                if let Some(tab) = self.tab_mut() {
                    tab.panes.resize(event.split, event.ratio);
                }
            }
            Message::TabPressed(index) => self.select(index),
            Message::TabMoved(from, to) => self.move_tab(from, to),
            Message::TabHovered(index) => self.hovered_tab = index,
            _ => {}
        }
    }

    pub(super) fn on_event(&mut self, id: PaneId, event: TermEvent) -> Task<Message> {
        let active = self.active;
        let Some((index, _)) = self.locate(id) else { return Task::none() };
        let profile = self.tabs[index].profile;
        let palette = profile.palette(&self.paint.tokens);
        let Some(pane) = self.pane_mut(id) else { return Task::none() };
        match event {
            TermEvent::Wakeup => {
                if index != active {
                    self.tabs[index].activity = true;
                }
                self.rescan_hints(id);
            }
            TermEvent::Title(title) => pane.title = Some(title),
            TermEvent::ResetTitle => pane.title = None,
            TermEvent::ClipboardStore(ClipboardType::Clipboard, text) => return clipboard::write(text),
            TermEvent::ClipboardStore(ClipboardType::Selection, text) => return clipboard::write_primary(text),
            TermEvent::ColorRequest(index, format) => {
                let rgb = palette.query(pane.term.lock().colors(), index);
                pane.write(format(rgb).into_bytes());
            }
            TermEvent::PtyWrite(text) => pane.write(text.into_bytes()),
            TermEvent::TextAreaSizeRequest(format) => pane.write(format(pane.window_size()).into_bytes()),
            TermEvent::Bell => return self.bell(id, index),
            TermEvent::ChildExit(status) => return self.exited(id, status),
            TermEvent::ClipboardLoad(..)
            | TermEvent::Exit
            | TermEvent::CursorBlinkingChange
            | TermEvent::MouseCursorDirty => {}
        }
        Task::none()
    }

    fn bell(&mut self, id: PaneId, index: usize) -> Task<Message> {
        if self.prefs.visual_bell {
            self.flashes.insert(id, (Instant::now(), Flash::Bell));
        }
        if index != self.active {
            self.tabs[index].bell = true;
        }
        let quiet = self.rung.is_some_and(|at| at.elapsed() < BELL_GAP);
        if self.prefs.audible_bell
            && self.sounds
            && !quiet
            && let Some(file) = sound::bell_file(self.prefs.bell_sound.as_deref())
        {
            self.rung = Some(Instant::now());
            sound::play(file);
        }
        Task::done(Message::Window(WindowAction::Attention))
    }

    pub(super) fn on_action(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Resize(id, cells, cell) => {
                if let Some(pane) = self.pane_mut(id) {
                    pane.resize(cells, cell);
                }
                self.hint_mode = None;
            }
            Action::Focus(id) => {
                self.dismiss_menu();
                self.hint_mode = None;
                self.focus_pane(id);
            }
            Action::Selected(id) => {
                let text = self.pane_mut(id).and_then(|pane| pane.term.lock().selection_to_string());
                if let Some(text) = text.filter(|text| !text.is_empty() && self.prefs.copy_on_select) {
                    return clipboard::write_primary(text);
                }
            }
            Action::PastePrimary(id) => {
                self.focus_pane(id);
                return clipboard::read_primary().map(Message::Pasted);
            }
            Action::Open(uri) => return self.update(Message::Open(uri)),
            Action::Context(id, at, link) => {
                self.focus_pane(id);
                self.menu = Some(Menu::new(MenuKind::Context(link), at, None));
            }
        }
        Task::none()
    }

    pub(super) fn settle_prompts(&mut self) {
        let mut prompts = std::mem::take(&mut self.prompts);
        prompts.retain(|id, prompt| self.pane(*id).is_some_and(|pane| prompt.settle(&mut pane.term.lock())));
        self.prompts = prompts;
    }
}
