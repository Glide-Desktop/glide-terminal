use std::time::Instant;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::Processor;

use super::App;
use crate::terminal::Flash;
use crate::{dnd, marks};

impl App {
    pub(super) fn select_all(&self) {
        if let Some(pane) = self.focused() {
            let mut term = pane.term.lock();
            let mut selection =
                Selection::new(SelectionType::Simple, GridPoint::new(term.topmost_line(), Column(0)), Side::Left);
            selection.update(GridPoint::new(term.bottommost_line(), term.last_column()), Side::Right);
            term.selection = Some(selection);
        }
    }

    pub(super) fn clear_scrollback(&self) {
        if let Some(pane) = self.focused() {
            let mut term = pane.term.lock();
            let line = term.grid().cursor.point.line.0.max(0) as usize;
            if !term.mode().contains(TermMode::ALT_SCREEN) && line > 0 {
                let region = Line(0)..Line(term.screen_lines() as i32);
                term.grid_mut().scroll_up(&region, line);
                term.grid_mut().cursor.point.line = Line(0);
            }
            term.grid_mut().clear_history();
            term.selection = None;
        }
    }

    pub(super) fn reset(&self) {
        if let Some(pane) = self.focused() {
            let mut processor: Processor = Processor::new();
            processor.advance(&mut *pane.term.lock(), b"\x1bc");
            pane.write(&b"\x0c"[..]);
        }
    }

    pub(super) fn jump(&mut self, direction: Direction, bookmarks: bool) {
        if let Some(pane) = self.focused() {
            let id = pane.id;
            if marks::jump(&mut pane.term.lock(), direction, bookmarks) {
                self.flashes.insert(id, (Instant::now(), Flash::Mark));
            }
        }
    }

    #[must_use]
    pub(crate) fn man_topic(&self) -> Option<String> {
        let selected = self.focused()?.term.lock().selection_to_string()?;
        man_topic(&selected).map(str::to_string)
    }

    pub(super) fn dropped(&mut self, dropped: dnd::Dropped) {
        let (text, at) = match dropped {
            dnd::Dropped::Hover(at) => {
                self.drop_at = at;
                return;
            }
            dnd::Dropped::Paths(paths, at) => {
                let mut bytes = Vec::new();
                for path in &paths {
                    bytes.extend(dnd::quote_bytes(path));
                    bytes.push(b' ');
                }
                self.drop_at = None;
                if self.focus_drop(at) {
                    self.paste_bytes(&bytes);
                }
                return;
            }
            dnd::Dropped::Text(text, at) => (text, at),
        };
        self.drop_at = None;
        if self.focus_drop(at) {
            self.paste(&text);
        }
    }

    fn focus_drop(&mut self, at: (f32, f32)) -> bool {
        if let Some(handle) = crate::chrome::pane_at(self, at)
            && let Some(tab) = self.tab_mut()
        {
            tab.focus = handle;
            return true;
        }
        false
    }

    pub(super) fn paste(&mut self, text: &str) {
        self.paste_bytes(text.as_bytes());
    }

    fn paste_bytes(&mut self, text: &[u8]) {
        let Some(pane) = self.focused() else { return };
        let mut term = pane.term.lock();
        let bracketed = term.mode().contains(TermMode::BRACKETED_PASTE);
        term.scroll_display(Scroll::Bottom);
        drop(term);
        let text = dnd::without_controls(text);
        let mut bytes = Vec::new();
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        for (index, &byte) in text.iter().enumerate() {
            if bracketed {
                bytes.push(byte);
            } else if byte == b'\n' {
                if index == 0 || text[index - 1] != b'\r' {
                    bytes.push(b'\r');
                }
            } else {
                bytes.push(byte);
            }
        }
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        pane.write(bytes);
    }
}
pub(super) fn man_topic(selected: &str) -> Option<&str> {
    let topic = selected.trim();
    let word = |c: char| c.is_alphanumeric() || "-_.:+".contains(c);
    let usable = !topic.is_empty() && !topic.starts_with('-') && topic.len() <= 64 && topic.chars().all(word);
    usable.then_some(topic)
}
