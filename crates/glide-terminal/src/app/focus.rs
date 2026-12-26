use std::time::Instant;

use alacritty_terminal::term::TermMode;
use glide_sdk::window::Window;

use super::App;
use crate::session::PaneId;

impl App {
    #[must_use]
    pub const fn window_focused(&self) -> bool {
        self.window.focused
    }

    #[must_use]
    pub fn edge_to_edge(&self) -> bool {
        self.window.edge_to_edge()
    }

    #[must_use]
    pub(crate) fn pane_focused(&self, id: PaneId) -> bool {
        self.reported_focus == Some(id)
    }

    pub fn follow_window(&mut self, window: Window) {
        if window.focused != self.window.focused {
            self.typed = Instant::now();
            if window.focused {
                self.refresh_panes();
            }
        }
        self.window = window;
        self.sync_focus();
    }

    fn refresh_panes(&mut self) {
        for tab in &mut self.tabs {
            tab.panes.iter_mut().for_each(|(_, pane)| pane.refresh());
        }
        self.sync_tabs();
    }

    pub(super) fn sync_focus(&mut self) {
        let focused = self.focused().map(|pane| pane.id);
        if self.find.as_ref().is_some_and(|find| find.pane.is_some() && find.pane != focused) {
            self.find = None;
        }
        if self.hint_mode.as_ref().is_some_and(|mode| Some(mode.pane) != focused) {
            self.hint_mode = None;
        }
        let next = focused.filter(|_| self.window.focused && self.confirm.is_none() && self.find.is_none());
        if self.reported_focus == next {
            return;
        }
        for (id, active) in [(self.reported_focus, false), (next, true)] {
            if let Some(pane) = id.and_then(|id| self.pane(id)) {
                let mut term = pane.term.lock();
                term.is_focused = active;
                if term.mode().contains(TermMode::FOCUS_IN_OUT) {
                    pane.write(if active { &b"\x1b[I"[..] } else { &b"\x1b[O"[..] });
                }
            }
        }
        self.reported_focus = next;
        self.typed = Instant::now();
    }
}
