mod appearance;
mod arguments;
mod closing;
mod commands;
mod events;
mod finding;
mod focus;
mod hinting;
mod keys;
mod menus;
mod opening;
mod remote;
mod selection;
mod tabs;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use alacritty_terminal::term::TermMode;
use glide_sdk::Paint;
use glide_sdk::anim::Lingering;
use glide_sdk::look::Look as ShellLook;
use glide_sdk::theme::motion;
use glide_sdk::window::Window;
use iced::keyboard::{self, Modifiers};
use iced::{Point, Size, Subscription, Task, clipboard, window};

use crate::config::{self, Preferences};
use crate::dnd;
use crate::i18n::Lang;
use crate::marks;
use crate::session::{self, Bus, Feed, Launch, PaneId};
use crate::terminal::Flash;

use appearance::{BLINK, BLINK_REST, family};
pub(crate) use arguments::local_uri_path;
pub use arguments::{parse_args, uri_path};
pub use closing::{Confirm, Scope};
pub use commands::{Command, shortcut_label};
pub use events::Message;
pub use finding::{Find, escape};
pub use hinting::HintMode;
pub use menus::{Menu, MenuKind};
pub use tabs::{Tab, TabId};

pub const FIND_ID: &str = "find";
const POLL: Duration = Duration::from_secs(1);

pub struct App {
    pub prefs: Preferences,
    pub paint: Paint,
    pub lang: Lang,
    sounds: bool,
    rung: Option<Instant>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub find: Option<Find>,
    pub(crate) find_hold: Lingering<crate::chrome::FindView>,
    pub hint_mode: Option<HintMode>,
    pub notice: Option<(String, Instant)>,
    pub drop_at: Option<(f32, f32)>,
    handles: Option<dnd::Handles>,
    pub menu: Option<Menu>,
    pub confirm: Option<Confirm>,
    pub closing_confirm: Option<Confirm>,
    pub hovered_tab: Option<usize>,
    pub window: Window,
    pub error: Option<String>,
    zoom: f32,
    font: iced::Font,
    modifiers: Modifiers,
    reported_focus: Option<PaneId>,
    shell_look: ShellLook,
    typed: Instant,
    flashes: HashMap<PaneId, (Instant, Flash)>,
    prompts: HashMap<PaneId, marks::Prompt>,
    launch: Launch,
    bus: Option<Bus>,
    next_id: u64,
    awaiting: Option<Instant>,
    pending: Vec<crate::service::OpenTab>,
    shortcuts_asked: bool,
}

fn home() -> Option<PathBuf> {
    glide_config::home()
}

impl App {
    pub fn new() -> (Self, Task<Message>) {
        let (mut app, task) = Self::with_launch(parse_args(std::env::args().skip(1)));
        if std::env::args().any(|arg| arg == "--service") {
            app.awaiting = Some(Instant::now());
        }
        (app, task)
    }

    pub(crate) fn with_launch(mut launch: Launch) -> (Self, Task<Message>) {
        let look = ShellLook::load();
        motion::set_scale(look.motion_scale);
        let prefs = config::load();
        crate::login_env::set_enabled(prefs.login_environment);
        crate::login_env::warm();
        if launch.command.is_none()
            && let Some(shell) = prefs.shell.clone()
        {
            launch.command = Some(config::shell_command(&shell).unwrap_or((shell, Vec::new())));
        }
        let app = Self {
            paint: look.paint(),
            lang: look.lang(),
            sounds: look.sounds,
            rung: None,
            font: family(&prefs),
            modifiers: Modifiers::empty(),
            prefs,
            tabs: Vec::new(),
            active: 0,
            find: None,
            find_hold: Lingering::default(),
            hint_mode: None,
            notice: None,
            handles: None,
            drop_at: None,
            menu: None,
            confirm: None,
            closing_confirm: None,
            hovered_tab: None,
            window: Window { size: Size::new(960.0, 600.0), ..Window::default() },
            error: None,
            zoom: 0.0,
            reported_focus: None,
            shell_look: look,
            typed: Instant::now(),
            flashes: HashMap::new(),
            prompts: HashMap::new(),
            launch,
            bus: None,
            next_id: 1,
            awaiting: None,
            pending: Vec::new(),
            shortcuts_asked: false,
        };
        let handles = glide_sdk::window::handles().map(Message::Handles);
        (app, handles)
    }

    #[must_use]
    pub fn view(&self) -> iced::Element<'_, Message> {
        crate::chrome::view(self)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            Subscription::run(session::feed).map(Message::Feed),
            Subscription::run(crate::service::requests).map(Message::Remote),
            Subscription::run(config::changes).map(Message::Prefs),
        ];
        if self.awaiting.is_some() || self.notice.is_some() || self.find_outdated() {
            subscriptions.push(iced::time::every(POLL).map(|_| Message::Tick));
        }
        if self.reported_focus.is_some()
            && !motion::is_disabled()
            && self.typed.elapsed() < BLINK_REST
            && self.focused().is_some_and(|pane| {
                let term = pane.term.lock();
                term.cursor_style().blinking && term.mode().contains(TermMode::SHOW_CURSOR)
            })
        {
            subscriptions.push(iced::time::every(BLINK).map(|_| Message::Blink));
        }
        if let Some(handles) = self.handles {
            subscriptions.push(Subscription::run_with(handles, dnd::events).map(Message::Dropped));
        }
        if self.animating() {
            subscriptions.push(window::frames().map(|_| Message::Frame));
        }
        Subscription::batch(subscriptions)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.update_message(message);
        self.sync_focus();
        self.sync_tabs();
        task
    }

    fn update_message(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Prefs(values) => {
                self.apply_prefs(Preferences::from_values(&values));
                Task::none()
            }
            Message::Feed(Feed::Connected(bus)) => self.connected(bus),
            Message::Feed(Feed::Events(events)) => {
                let tasks: Vec<_> = events.into_iter().map(|(id, signal)| self.on_signal(id, signal)).collect();
                self.settle_prompts();
                Task::batch(tasks)
            }
            Message::Terminal(action) => self.on_action(action),
            Message::Key(event, captured) => self.on_key(&event, captured),
            Message::Command(command) => self.command(command),
            Message::Handles(_)
            | Message::Dropped(_)
            | Message::Exported(_)
            | Message::PaneClicked(_)
            | Message::SplitResized(_)
            | Message::TabPressed(_)
            | Message::TabMoved(..)
            | Message::TabHovered(_) => {
                self.on_layout(message);
                Task::none()
            }
            Message::FindInput(_)
            | Message::FindSubmit
            | Message::FindCase
            | Message::FindClose
            | Message::Found(_) => self.on_find(message),
            Message::CloseRequested
            | Message::Tick
            | Message::Blink
            | Message::Frame
            | Message::Window(_)
            | Message::Remote(_) => self.on_window(&message),
            Message::Pasted(text) => {
                if let Some(text) = text {
                    self.paste(&text);
                }
                Task::none()
            }
            Message::Open(uri) => self.open_uri(&uri),
            Message::CopyText(text) => {
                self.dismiss_menu();
                clipboard::write(text)
            }
            Message::Dismiss => {
                self.dismiss_menu();
                Task::none()
            }
            Message::MenuHovered(index) => {
                if let Some(menu) = &mut self.menu {
                    menu.selected = Some(index);
                }
                Task::none()
            }
            Message::HeaderMenu => {
                self.toggle_menu(MenuKind::Window, Point::new(8.0, crate::chrome::HEADER));
                Task::none()
            }
            Message::DefaultSaved(prefs, result) => {
                match result {
                    Ok(()) => self.prefs = *prefs,
                    Err(error) => self.error = Some(error),
                }
                Task::none()
            }
            Message::Confirm(accepted) => self.confirmed(accepted),
        }
    }
}

impl glide_sdk::App for App {
    type Message = Message;

    fn new(_: &mut glide_sdk::Shell<Message>) -> (Self, Task<Message>) {
        Self::new()
    }

    fn title(&self, _: &glide_sdk::Shell<Message>) -> String {
        Self::title(self)
    }

    fn update(&mut self, message: Message, shell: &mut glide_sdk::Shell<Message>) -> Task<Message> {
        if let Message::Window(action) = message {
            shell.window_action(action);
        }
        let task = Self::update(self, message);
        self.offer_shortcuts(shell);
        task
    }

    fn view<'a>(&'a self, _: &'a glide_sdk::Shell<Message>) -> iced::Element<'a, Message> {
        Self::view(self)
    }

    fn subscription(&self) -> Subscription<Message> {
        Self::subscription(self)
    }

    fn close_requested(&mut self, _: &mut glide_sdk::Shell<Message>) -> Task<Message> {
        Self::update(self, Message::CloseRequested)
    }

    fn window_changed(&mut self, shell: &mut glide_sdk::Shell<Message>) -> Task<Message> {
        self.follow_window(*shell.window());
        Task::none()
    }

    fn key(&mut self, event: &keyboard::Event, captured: bool, shell: &mut glide_sdk::Shell<Message>) -> Task<Message> {
        let task = Self::update(self, Message::Key(event.clone(), captured));
        self.offer_shortcuts(shell);
        task
    }

    fn paint(&self, _: &glide_sdk::Shell<Message>) -> Paint {
        self.paint
    }

    fn look_changed(&mut self, shell: &mut glide_sdk::Shell<Message>) -> Task<Message> {
        self.follow_look(shell.look(), *shell.paint());
        Task::none()
    }
}
