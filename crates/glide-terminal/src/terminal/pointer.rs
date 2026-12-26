use std::time::{Duration, Instant};

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Cell, Hyperlink};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::{Term, TermMode};
use glide_sdk::widget::cells::{Metrics, thumb};
use iced::{Point, Rectangle, keyboard, mouse};

use super::{Action, State, Terminal};
use crate::input::{self, Button};
use crate::marks;
use crate::session::{Cells, Listener};

const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const BAR_ZONE: f32 = 12.0;
const SCROLL_STEP: Duration = Duration::from_millis(50);
const MAX_SCROLL_LINES: i32 = 10;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Link {
    Osc(Hyperlink),
    Text(Match, String),
}

impl Link {
    fn uri(&self) -> &str {
        match self {
            Self::Osc(link) => link.uri(),
            Self::Text(_, uri) => uri,
        }
    }
    pub(super) fn covers(&self, point: GridPoint, cell: &Cell) -> bool {
        match self {
            Self::Osc(link) => cell.hyperlink().as_ref() == Some(link),
            Self::Text(range, _) => range.contains(&point),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) enum Drag {
    #[default]
    None,
    Select {
        moved: bool,
        option: bool,
    },
    Scrollbar,
}

struct Hit {
    row: usize,
    column: usize,
    side: Side,
    point: GridPoint,
}

impl Terminal<'_> {
    pub(super) fn release_grab(&self, state: &mut State, metrics: &Metrics) {
        if let Some(held) = state.held.take() {
            let hit = locate(Point::ORIGIN, metrics, self.pane.cells, 0);
            self.report(
                *self.pane.term.lock().mode(),
                [Button::Left, Button::Middle, Button::Right][usize::from(held)],
                false,
                &hit,
                state.modifiers,
            );
        }
    }

    const MAX_WHEEL_LINES: usize = 200;

    fn report(&self, mode: TermMode, button: Button, pressed: bool, hit: &Hit, modifiers: keyboard::Modifiers) {
        if let Some(bytes) = input::mouse_report(mode, button, pressed, hit.column, hit.row, modifiers) {
            self.pane.write(bytes);
        }
    }

    pub(super) fn press(
        &self, state: &mut State, button: mouse::Button, local: Point, absolute: Point, bounds: Rectangle,
    ) -> Option<Action> {
        let metrics = state.metrics?;
        let mut term = self.pane.term.lock();
        let mode = *term.mode();
        let hit = locate(local, &metrics, self.pane.cells, term.grid().display_offset());
        let reporting = mode.intersects(TermMode::MOUSE_MODE) && !state.modifiers.shift();
        let focus = (!self.focused).then_some(Action::Focus(self.pane.id));
        match button {
            mouse::Button::Left if local.x > bounds.width - BAR_ZONE && term.history_size() > 0 => {
                state.drag = Drag::Scrollbar;
                drop(term);
                self.drag_scrollbar(local, bounds);
                return focus;
            }
            mouse::Button::Left if reporting => {
                state.held = Some(0);
                self.report(mode, Button::Left, true, &hit, state.modifiers);
                return focus;
            }
            mouse::Button::Left => {}
            mouse::Button::Middle if reporting => {
                state.held = Some(1);
                self.report(mode, Button::Middle, true, &hit, state.modifiers);
                return None;
            }
            mouse::Button::Middle => return Some(Action::PastePrimary(self.pane.id)),
            mouse::Button::Right if reporting => {
                state.held = Some(2);
                self.report(mode, Button::Right, true, &hit, state.modifiers);
                return None;
            }
            mouse::Button::Right => {
                let link = link_at(&term, hit.point, state.urls.get_or_insert_with(url_search));
                return Some(Action::Context(self.pane.id, absolute, link.map(|link| link.uri().to_string())));
            }
            _ => return None,
        }
        if state.modifiers.control()
            && let Some(link) = link_at(&term, hit.point, state.urls.get_or_insert_with(url_search))
        {
            state.hover = None;
            return Some(Action::Open(link.uri().to_string()));
        }
        let now = Instant::now();
        let count = match state.clicks {
            Some((at, point, count)) if now - at < DOUBLE_CLICK && point == hit.point => count % 3 + 1,
            _ => 1,
        };
        state.clicks = Some((now, hit.point, count));
        let option = state.modifiers.alt() && count == 1;
        let kind = match count {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ if option => SelectionType::Block,
            _ => SelectionType::Simple,
        };
        let extend = state.modifiers.shift() && count == 1;
        if let (true, Some(selection)) = (extend, term.selection.as_mut()) {
            selection.update(hit.point, hit.side);
        } else {
            term.selection = Some(Selection::new(kind, hit.point, hit.side));
        }
        state.drag = Drag::Select { moved: count > 1, option };
        focus
    }

    fn drag_scrollbar(&self, local: Point, bounds: Rectangle) {
        let mut term = self.pane.term.lock();
        let history = term.history_size();
        let lines = term.screen_lines();
        let bar = thumb(Rectangle::with_size(bounds.size()), lines, history, 0);
        let track = bounds.height - 8.0 - bar.height;
        let progress = ((local.y - 4.0 - bar.height / 2.0) / track.max(1.0)).clamp(0.0, 1.0);
        let target = ((1.0 - progress) * history as f32).round() as i32;
        let current = term.grid().display_offset() as i32;
        term.scroll_display(Scroll::Delta(target - current));
    }

    pub(super) fn moved(&self, state: &mut State, local: Point, bounds: Rectangle, over: bool) -> bool {
        let Some(metrics) = state.metrics else { return false };
        let near = over && local.x > bounds.width - BAR_ZONE;
        let mut redraw = near != state.near_bar;
        state.near_bar = near;
        if state.drag == Drag::Scrollbar {
            self.drag_scrollbar(local, bounds);
            return true;
        }
        let mut term = self.pane.term.lock();
        let mode = *term.mode();
        if let Drag::Select { moved, .. } = &mut state.drag {
            let hit = locate(local, &metrics, self.pane.cells, term.grid().display_offset());
            if let Some(selection) = term.selection.as_mut() {
                selection.update(hit.point, hit.side);
            }
            *moved = true;
            return true;
        }
        let hit = locate(local, &metrics, self.pane.cells, term.grid().display_offset());
        let motion =
            mode.contains(TermMode::MOUSE_MOTION) || (mode.contains(TermMode::MOUSE_DRAG) && state.held.is_some());
        if motion && !state.modifiers.shift() && state.reported != Some((hit.row, hit.column)) {
            state.reported = Some((hit.row, hit.column));
            self.report(mode, Button::Moved(state.held), true, &hit, state.modifiers);
        }
        let hover = if state.modifiers.control() && over {
            link_at(&term, hit.point, state.urls.get_or_insert_with(url_search))
        } else {
            None
        };
        redraw |= hover != state.hover;
        state.hover = hover;
        redraw
    }

    pub(super) fn scroll_selection(
        &self, state: &mut State, local: Point, bounds: Rectangle, now: Instant,
    ) -> Option<Instant> {
        let lines = scroll_lines(local.y, bounds.height, state.metrics?.cell.height);
        if !matches!(state.drag, Drag::Select { .. }) || lines == 0 {
            state.scrolled = None;
            return None;
        }
        if state.scrolled.is_none_or(|at| now.saturating_duration_since(at) >= SCROLL_STEP) {
            state.scrolled = Some(now);
            self.pane.term.lock().scroll_display(Scroll::Delta(lines));
            self.moved(state, local, bounds, false);
        }
        state.scrolled.map(|at| at + SCROLL_STEP)
    }

    pub(super) fn released(&self, state: &mut State, button: mouse::Button, local: Point) -> Option<Action> {
        let metrics = state.metrics?;
        if !releases_grab(state, button) {
            return None;
        }
        let drag = std::mem::take(&mut state.drag);
        let mut term = self.pane.term.lock();
        let mode = *term.mode();
        let hit = locate(local, &metrics, self.pane.cells, term.grid().display_offset());
        if let Some(held) = state.held.take() {
            let button = [Button::Left, Button::Middle, Button::Right][usize::from(held)];
            self.report(mode, button, false, &hit, state.modifiers);
            return None;
        }
        if button != mouse::Button::Left {
            return None;
        }
        match drag {
            Drag::Select { moved: false, option: true } if !mode.contains(TermMode::ALT_SCREEN) => {
                term.selection = None;
                self.pane.write(arrows(&term, hit.point));
                None
            }
            Drag::Select { .. } if term.selection.as_ref().is_some_and(|selection| !selection.is_empty()) => {
                Some(Action::Selected(self.pane.id))
            }
            Drag::Select { .. } => {
                term.selection = None;
                None
            }
            _ => None,
        }
    }

    pub(super) fn wheel(&self, state: &mut State, delta: mouse::ScrollDelta, local: Point) {
        let Some(metrics) = state.metrics else { return };
        state.wheel += match delta {
            mouse::ScrollDelta::Lines { y, .. } => y * 3.0,
            mouse::ScrollDelta::Pixels { y, .. } => y / metrics.cell.height,
        };
        let whole = state.wheel.trunc();
        state.wheel -= whole;
        if whole == 0.0 {
            return;
        }
        let up = whole > 0.0;
        let count = (whole.abs() as usize).min(Self::MAX_WHEEL_LINES);
        let mut term = self.pane.term.lock();
        let mode = *term.mode();
        let hit = locate(local, &metrics, self.pane.cells, term.grid().display_offset());
        if mode.intersects(TermMode::MOUSE_MODE) && !state.modifiers.shift() {
            let button = if up { Button::WheelUp } else { Button::WheelDown };
            for _ in 0..count.min(10) {
                self.report(mode, button, true, &hit, state.modifiers);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) && !state.modifiers.shift() {
            let key = match (up, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            self.pane.write(key.repeat(count));
        } else {
            term.scroll_display(Scroll::Delta(if up { count as i32 } else { -(count as i32) }));
        }
    }
}

pub(super) fn scroll_lines(y: f32, height: f32, cell: f32) -> i32 {
    let past = if y < 0.0 { -y } else { (height - y).min(0.0) };
    let lines = (past.abs() / cell).ceil().min(MAX_SCROLL_LINES as f32) as i32;
    if past < 0.0 { -lines } else { lines }
}

pub(super) fn releases_grab(state: &State, button: mouse::Button) -> bool {
    match state.held {
        Some(held) => [mouse::Button::Left, mouse::Button::Middle, mouse::Button::Right][usize::from(held)] == button,
        None => state.drag == Drag::None || button == mouse::Button::Left,
    }
}

fn locate(local: Point, metrics: &Metrics, cells: Cells, offset: usize) -> Hit {
    let hit = metrics.locate(local, cells.into());
    let (row, column) = (hit.row, hit.column);
    let side = if hit.right_half { Side::Right } else { Side::Left };
    Hit { row, column, side, point: GridPoint::new(Line(row as i32 - offset as i32), Column(column)) }
}

fn link_at(term: &Term<Listener>, point: GridPoint, urls: &mut RegexSearch) -> Option<Link> {
    if let Some(link) = term.grid()[point].hyperlink().filter(|link| !marks::is_mark(link.uri())) {
        return Some(Link::Osc(link));
    }
    let start = term.line_search_left(point);
    let end = term.line_search_right(point);
    RegexIter::new(start, end, Direction::Right, term, urls).find(|found| found.contains(&point)).map(|found| {
        let uri = term.bounds_to_string(*found.start(), *found.end());
        Link::Text(found, crate::hints::clean_url(&uri).to_string())
    })
}

fn arrows(term: &Term<Listener>, target: GridPoint) -> Vec<u8> {
    let cursor = term.grid().cursor.point;
    let columns = term.columns() as i64;
    let distance = (i64::from(target.line.0) - i64::from(cursor.line.0)) * columns + target.column.0 as i64
        - cursor.column.0 as i64;
    let step: &[u8] = if distance < 0 { b"\x1b[D" } else { b"\x1b[C" };
    step.repeat(distance.unsigned_abs().min(2000) as usize)
}

fn url_search() -> RegexSearch {
    RegexSearch::new(crate::hints::URLS).expect("the URL pattern compiles")
}
