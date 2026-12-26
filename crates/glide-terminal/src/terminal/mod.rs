mod paint;
mod pointer;
#[cfg(test)]
mod tests;

use alacritty_terminal::grid::Dimensions;
use std::cell::RefCell;
use std::time::Instant;

use alacritty_terminal::index::Point as GridPoint;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::RegexSearch;
use glide_sdk::anim::{Motion, Speed};
use glide_sdk::widget::cells::{Metrics, Painter};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::border::Radius;
use iced::{Border, Color, Element, Event, Font, Length, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse};

use crate::hints::Hint;
use crate::profile::{Palette, color};
use crate::session::{Cells, Pane, PaneId};

use paint::{BAR_ALPHA, joined};
use pointer::{Drag, Link};

#[derive(Debug, Clone)]
pub enum Action {
    Resize(PaneId, Cells, Size),
    Focus(PaneId),
    Selected(PaneId),
    PastePrimary(PaneId),
    Open(String),
    Context(PaneId, Point, Option<String>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fonts {
    pub regular: Font,
    pub size: f32,
    pub line_height: f32,
}

impl Fonts {
    fn styled(self, flags: Flags) -> Font {
        Font {
            weight: if flags.contains(Flags::BOLD) { iced::font::Weight::Bold } else { self.regular.weight },
            style: if flags.contains(Flags::ITALIC) { iced::font::Style::Italic } else { self.regular.style },
            ..self.regular
        }
    }
}

const STYLES: [Flags; 4] = [Flags::empty(), Flags::BOLD, Flags::ITALIC, Flags::BOLD_ITALIC];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub palette: Palette,
    pub fonts: Fonts,
    pub bold_bright: bool,
    pub accent: Color,
    pub bookmark: Color,
}

pub struct Terminal<'a> {
    pane: &'a Pane,
    look: Look,
    focused: bool,
    blink: bool,
    find: Option<&'a str>,
    hints: Option<(&'a [Hint], &'a str)>,
    flash: Option<(Flash, f32)>,
    corners: Radius,
    drop_target: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flash {
    Bell,
    Mark,
}

impl<'a> Terminal<'a> {
    #[must_use]
    pub fn new(pane: &'a Pane, look: Look, focused: bool) -> Self {
        Self {
            pane,
            look,
            focused,
            blink: true,
            find: None,
            hints: None,
            flash: None,
            corners: Radius::default(),
            drop_target: false,
        }
    }

    #[must_use]
    pub fn drop_target(mut self, target: bool) -> Self {
        self.drop_target = target;
        self
    }

    #[must_use]
    pub fn hints(mut self, hints: Option<(&'a [Hint], &'a str)>) -> Self {
        self.hints = hints;
        self
    }

    #[must_use]
    pub fn corners(mut self, corners: Radius) -> Self {
        self.corners = corners;
        self
    }

    #[must_use]
    pub fn blink(mut self, visible: bool) -> Self {
        self.blink = visible;
        self
    }

    #[must_use]
    pub fn find(mut self, pattern: Option<&'a str>) -> Self {
        self.find = pattern;
        self
    }

    #[must_use]
    pub fn flash(mut self, flash: Option<(Flash, f32)>) -> Self {
        self.flash = flash;
        self
    }
}

#[derive(Default)]
struct State {
    measured: Option<Fonts>,
    metrics: Option<Metrics>,
    joined: [Vec<bool>; 4],
    drag: Drag,
    scrolled: Option<Instant>,
    clicks: Option<(Instant, GridPoint, u8)>,
    modifiers: keyboard::Modifiers,
    held: Option<u8>,
    reported: Option<(usize, usize)>,
    wheel: f32,
    hover: Option<Link>,
    near_bar: bool,
    bar: Option<Motion>,
    drop: Option<Motion>,
    urls: Option<RegexSearch>,
    find: RefCell<Option<(String, Option<RegexSearch>)>>,
}

impl Widget<Action, Theme, Renderer> for Terminal<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let fonts = self.look.fonts;
        if state.measured.map(|measured| measured.regular) != Some(fonts.regular) {
            state.joined = STYLES.map(|flags| joined(fonts.styled(flags)));
        }
        if state.metrics.is_none() || state.measured != Some(fonts) {
            state.metrics = Some(Metrics::measure(fonts.regular, fonts.size, fonts.line_height));
            state.measured = Some(fonts);
        }
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Action>, _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let Some(metrics) = state.metrics else { return };
        let bounds = layout.bounds();
        let cells = Cells::from(metrics.grid(bounds));
        if cells != self.pane.cells || metrics.cell != self.pane.cell_size {
            shell.publish(Action::Resize(self.pane.id, cells, metrics.cell));
        }
        let bar_target = self.bar_target(state);
        let bar = state.bar.get_or_insert_with(|| Motion::at(bar_target));
        let drop = state.drop.get_or_insert_with(|| Motion::at(f32::from(self.drop_target)));
        let started = bar.to(bar_target, Speed::COLOR) | drop.to(f32::from(self.drop_target), Speed::COLOR);
        let redraw = matches!(event, Event::Window(iced::window::Event::RedrawRequested(_)));
        if started || (redraw && (bar.animating(Speed::COLOR) || drop.animating(Speed::COLOR))) {
            shell.request_redraw();
        }
        let local = cursor.position().map(|position| Point::ORIGIN + (position - bounds.position()));
        let over = cursor.is_over(bounds);
        let action = match event {
            Event::Window(iced::window::Event::RedrawRequested(now)) => {
                if let Some(next) = local.and_then(|local| self.scroll_selection(state, local, bounds, *now)) {
                    shell.request_redraw_at(next);
                }
                None
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
                let changed = match local {
                    Some(local) if over && state.drag == Drag::None => self.moved(state, local, bounds, over),
                    _ => state.hover.take().is_some(),
                };
                if changed {
                    shell.request_redraw();
                }
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) if over => {
                let (Some(local), Some(absolute)) = (local, cursor.position()) else { return };
                shell.capture_event();
                shell.request_redraw();
                self.press(state, *button, local, absolute, bounds)
            }
            Event::Mouse(mouse::Event::ButtonReleased(button)) if state.drag != Drag::None || state.held.is_some() => {
                shell.request_redraw();
                self.released(state, *button, local.unwrap_or(Point::ORIGIN))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let tracked = over || state.drag != Drag::None || state.held.is_some() || state.near_bar;
                if let Some(local) = local
                    && tracked
                    && self.moved(state, local, bounds, over)
                {
                    shell.request_redraw();
                }
                None
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                state.near_bar = false;
                state.hover = None;
                None
            }
            Event::Window(iced::window::Event::Unfocused) => {
                self.release_grab(state, &metrics);
                state.drag = Drag::None;
                state.modifiers = keyboard::Modifiers::empty();
                None
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if over => {
                if let Some(local) = local {
                    self.wheel(state, *delta, local);
                }
                shell.capture_event();
                shell.request_redraw();
                None
            }
            _ => None,
        };
        if let Some(action) = action {
            shell.publish(action);
        }
    }

    fn mouse_interaction(
        &self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, _viewport: &Rectangle, _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if !cursor.is_over(layout.bounds()) && state.drag == Drag::None {
            return mouse::Interaction::None;
        }
        if state.hover.is_some() {
            mouse::Interaction::Pointer
        } else if state.near_bar || state.drag == Drag::Scrollbar {
            mouse::Interaction::Idle
        } else {
            mouse::Interaction::Text
        }
    }

    fn draw(
        &self, tree: &Tree, renderer: &mut Renderer, _theme: &Theme, _style: &renderer::Style, layout: Layout<'_>,
        _cursor: mouse::Cursor, _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let Some(metrics) = state.metrics else { return };
        let bounds = layout.bounds();
        renderer.with_layer(bounds, |renderer| {
            let term = self.pane.term.lock();
            let palette = &self.look.palette;
            let backdrop =
                Quad { bounds, border: Border { radius: self.corners, ..Border::default() }, ..Quad::default() };
            renderer.fill_quad(backdrop, color(palette.query(term.colors(), 257), palette.opacity));
            let grid = Cells { columns: term.columns(), lines: term.screen_lines() };
            let mut painter = Painter::new(renderer, bounds, metrics, grid.into(), self.corners);
            let cursor = self.paint_cells(&mut painter, state, &term);
            if let Some((span, shape)) = cursor {
                self.paint_cursor(&mut painter, span, shape, palette.query(term.colors(), 258));
            }
            let offset = term.grid().display_offset();
            let (lines, history) = (term.screen_lines(), term.history_size());
            let bar = state.bar.map_or(0.0, |bar| bar.value(Speed::COLOR));
            if history > 0 && bar > 0.01 {
                painter.scrollbar(lines, history, offset, color(palette.foreground, BAR_ALPHA * bar));
            }
            match self.flash {
                Some((Flash::Bell, amount)) => {
                    painter.renderer.fill_quad(backdrop, color(palette.foreground, 0.14 * amount));
                }
                Some((Flash::Mark, amount)) => painter.band(0, Color { a: 0.22 * amount, ..self.look.accent }),
                None => {}
            }
            if let Some((hints, typed)) = self.hints {
                self.paint_hints(&mut painter, hints, typed, offset as i32, lines);
            }
            let drop = state.drop.map_or(f32::from(self.drop_target), |drop| drop.value(Speed::COLOR));
            if drop > 0.01 {
                let border = Border { color: Color { a: drop, ..self.look.accent }, width: 2.0, radius: self.corners };
                painter.outline(bounds, border, Color { a: 0.08 * drop, ..self.look.accent });
            }
            if let Some(Link::Osc(link)) = &state.hover {
                let ink = color(palette.query(term.colors(), 257), 1.0);
                self.paint_link_target(&mut painter, link.uri(), bounds, color(palette.foreground, 0.92), ink);
            }
        });
    }
}

impl<'a> From<Terminal<'a>> for Element<'a, Action> {
    fn from(terminal: Terminal<'a>) -> Self {
        Element::new(terminal)
    }
}
