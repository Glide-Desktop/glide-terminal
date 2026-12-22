use glide_sdk::window::Action as WindowAction;
use iced::Task;

use super::{App, Message, home};
use crate::session::Launch;

impl App {
    pub(super) fn on_remote(&mut self, request: &crate::service::Request) -> Task<Message> {
        match request {
            crate::service::Request::OpenTab(request) => {
                if self.bus.is_none() {
                    self.pending.push(request.clone());
                } else {
                    self.open_remote(request);
                }
                Task::none()
            }
            crate::service::Request::NewTab => {
                if self.bus.is_some() {
                    let launch = self.here();
                    self.open_tab(&launch);
                }
                Task::done(Message::Window(WindowAction::Activate))
            }
            crate::service::Request::FocusTab(id) => {
                let Some(index) = self.tabs.iter().position(|tab| tab.id.0 == *id) else {
                    return Task::none();
                };
                self.select(index);
                Task::done(Message::Window(WindowAction::Activate))
            }
        }
    }

    pub(super) fn open_remote(&mut self, request: &crate::service::OpenTab) {
        self.awaiting = None;
        let here = self.here();
        let launch = Launch {
            command: request.command.clone().or(here.command),
            directory: request.directory.clone().or(here.directory),
        };
        self.open_tab(&launch);
        if let (Some(handles), Some(token)) = (self.handles, request.token.clone()) {
            let _ = std::thread::Builder::new().name("glide-terminal-activate".into()).spawn(move || {
                let _ = glide_app::activation::activate(handles, &token);
            });
        }
    }

    pub(super) fn publish_tabs(&self) {
        let home = home();
        let tabs = self
            .tabs
            .iter()
            .filter_map(|tab| {
                let pane = tab.panes.get(tab.focus)?;
                let directory = pane.directory.as_ref().map_or_else(String::new, |dir| {
                    match home.as_deref().and_then(|home| dir.strip_prefix(home).ok()) {
                        Some(rest) if rest.as_os_str().is_empty() => String::from("~"),
                        Some(rest) => format!("~/{}", rest.display()),
                        None => dir.display().to_string(),
                    }
                });
                let title =
                    pane.title.clone().filter(|title| !title.is_empty()).unwrap_or_else(|| pane.process.clone());
                Some(crate::service::TabEntry { id: tab.id.0, title, directory })
            })
            .collect();
        crate::service::publish_tabs(tabs);
    }
}
