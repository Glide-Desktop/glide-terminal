use std::time::Instant;

use alacritty_terminal::vte::ansi::Processor;
use glide_sdk::anim::Reveal;
use glide_sdk::theme::motion;
use iced::Task;

use super::{App, Message, TabId};
use crate::config::OnExit;
use crate::i18n::Key as Text;
use crate::session::PaneId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Pane(PaneId),
    Tab(TabId),
    Window,
}

#[derive(Debug, Clone)]
pub struct Confirm {
    pub scope: Scope,
    pub processes: Vec<String>,
    pub opened: Instant,
    pub accept_focused: bool,
    pub reveal: Reveal,
}

impl App {
    pub(super) fn confirmed(&mut self, accepted: bool) -> Task<Message> {
        let Some(mut confirm) = self.confirm.take() else { return Task::none() };
        confirm.reveal.close(motion::t2());
        confirm.reveal = confirm.reveal.with_ease(motion::ease_io);
        let scope = confirm.scope;
        self.closing_confirm = Some(confirm);
        if accepted { self.close(scope) } else { Task::none() }
    }

    pub(super) fn request_close(&mut self, scope: Scope) -> Task<Message> {
        let mut busy = Vec::new();
        for tab in &mut self.tabs {
            for (_, pane) in tab.panes.iter_mut() {
                let inside = match scope {
                    Scope::Pane(id) => pane.id == id,
                    Scope::Tab(id) => tab.id == id,
                    Scope::Window => true,
                };
                if inside {
                    pane.refresh();
                    if pane.busy && !busy.contains(&pane.process) {
                        busy.push(pane.process.clone());
                    }
                }
            }
        }
        if self.prefs.confirm_close && !busy.is_empty() {
            self.dismiss_menu();
            let mut reveal = Reveal::closed().with_ease(motion::ease_out);
            reveal.open(motion::t2());
            self.closing_confirm = None;
            self.confirm =
                Some(Confirm { scope, processes: busy, opened: Instant::now(), accept_focused: false, reveal });
            return Task::none();
        }
        self.close(scope)
    }

    pub(super) fn close(&mut self, scope: Scope) -> Task<Message> {
        match scope {
            Scope::Window => return iced::exit(),
            Scope::Tab(id) => {
                let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else { return Task::none() };
                self.tabs.remove(index);
                if index < self.active || self.active >= self.tabs.len() {
                    self.active = self.active.saturating_sub(1);
                }
            }
            Scope::Pane(id) => {
                let Some((index, handle)) = self.locate(id) else { return Task::none() };
                let tab = &mut self.tabs[index];
                if tab.panes.len() > 1 {
                    if let Some((_, sibling)) = tab.panes.close(handle)
                        && tab.focus == handle
                    {
                        tab.focus = sibling;
                    }
                } else {
                    let id = tab.id;
                    return self.close(Scope::Tab(id));
                }
            }
        }
        self.flashes.retain(|id, _| self.tabs.iter().any(|tab| tab.handle(*id).is_some()));
        if self.tabs.is_empty() { iced::exit() } else { Task::none() }
    }

    pub(super) fn exited(&mut self, id: PaneId, status: std::process::ExitStatus) -> Task<Message> {
        let close = match self.prefs.on_exit {
            OnExit::Close => true,
            OnExit::CloseClean => status.success(),
            OnExit::Keep => false,
        };
        let lang = self.lang;
        let Some(pane) = self.pane_mut(id) else { return Task::none() };
        pane.exit = Some(status);
        pane.busy = false;
        if close {
            return self.close(Scope::Pane(id));
        }
        let note = match (status.code(), std::os::unix::process::ExitStatusExt::signal(&status)) {
            (Some(code), _) if code != 0 => format!("{} {code}]", Text::CompletedWithCode.text(lang)),
            (None, Some(signal)) => format!("{} {signal}]", Text::CompletedWithSignal.text(lang)),
            _ => Text::Completed.text(lang).to_string(),
        };
        let mut processor: Processor = Processor::new();
        processor.advance(&mut *pane.term.lock(), format!("\r\n\x1b[2m{note}\x1b[0m").as_bytes());
        Task::none()
    }
}
