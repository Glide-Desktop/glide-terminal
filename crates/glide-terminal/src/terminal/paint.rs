use alacritty_terminal::grid::{Dimensions, Indexed};
use alacritty_terminal::index::{Column, Direction, Line, Point as GridPoint};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::vte::ansi::{CursorShape, Rgb};
use glide_sdk::widget::cells::{Badge, Caret, Painter, Span, Underline};
use iced::{Color, Font, Point, Rectangle};

use super::pointer::Drag;
use super::{State, Terminal};
use crate::hints::Hint;
use crate::marks::{self, Mark};
use crate::profile::{color, mix};
use crate::session::Listener;

pub(super) const BAR_ALPHA: f32 = 0.55;
const BAR_REST: f32 = 0.58;

impl Terminal<'_> {
    pub(super) fn bar_target(&self, state: &State) -> f32 {
        let term = self.pane.term.lock();
        if term.history_size() == 0 {
            0.0
        } else if state.near_bar || state.drag == Drag::Scrollbar {
            1.0
        } else if term.grid().display_offset() > 0 {
            BAR_REST
        } else {
            0.0
        }
    }

    fn found_background(&self) -> Rgb {
        let warning = self.look.bookmark;
        mix(
            self.look.palette.background,
            Rgb {
                r: (warning.r * 255.0).round() as u8,
                g: (warning.g * 255.0).round() as u8,
                b: (warning.b * 255.0).round() as u8,
            },
            0.55,
        )
    }

    pub(super) fn paint_link_target(
        &self, painter: &mut Painter<'_>, uri: &str, bounds: Rectangle, fill: Color, ink: Color,
    ) {
        let (fonts, cell) = (self.look.fonts, painter.metrics().cell);
        let pad = glide_sdk::theme::SP2;
        let room = ((bounds.width - pad * 4.0) / cell.width.max(1.0)).floor().max(1.0) as usize;
        let shown: String = if uri.chars().count() > room {
            uri.chars().take(room.saturating_sub(1)).chain(std::iter::once('…')).collect()
        } else {
            uri.to_string()
        };
        let width = shown.chars().count() as f32 * cell.width + pad * 2.0;
        let height = cell.height + pad;
        let pill = Rectangle {
            x: bounds.x + pad,
            y: bounds.y + bounds.height - pad - height,
            width: width.min(bounds.width - pad * 2.0),
            height,
        };
        painter.badges(vec![Badge {
            pill,
            radius: glide_sdk::theme::R2,
            fill,
            label: shown,
            at: Point::new(pill.x + pad, pill.y + pad / 2.0),
            font: fonts.regular,
            ink,
            basic: false,
        }]);
    }

    pub(super) fn paint_hints(
        &self, painter: &mut Painter<'_>, hints: &[Hint], typed: &str, offset: i32, lines: usize,
    ) {
        let visible = |line: Line| {
            let row = line.0 + offset;
            (row >= 0 && (row as usize) < lines).then_some(row as usize)
        };
        let columns = self.pane.cells.columns;
        let accent = self.look.accent;
        let mut labels = Vec::new();
        for hint in hints.iter().filter(|hint| hint.label.starts_with(typed)) {
            let (start, end) = (*hint.range.start(), *hint.range.end());
            for line in (start.line.0..=end.line.0).map(Line) {
                let Some(row) = visible(line) else { continue };
                let from = if line == start.line { start.column.0 } else { 0 };
                let to = if line == end.line { end.column.0 + 1 } else { columns };
                painter.underline(Span::new(row, from, to.saturating_sub(from)), Underline::Single, accent);
            }
            if let Some(row) = visible(start.line) {
                labels.push((painter.rect(Span::new(row, start.column.0, hint.label.len())), hint.label.clone()));
            }
        }
        let bold = Font { weight: iced::font::Weight::Bold, ..self.look.fonts.regular };
        let badges = labels.into_iter().map(|(rect, label)| Badge {
            pill: Rectangle { x: rect.x - 2.0, width: rect.width + 4.0, ..rect },
            radius: glide_sdk::theme::R1,
            fill: accent,
            label,
            at: rect.position(),
            font: bold,
            ink: Color::WHITE,
            basic: true,
        });
        painter.badges(badges.collect());
    }

    pub(super) fn paint_cells(
        &self, painter: &mut Painter<'_>, state: &State, term: &Term<Listener>,
    ) -> Option<(Span, CursorShape)> {
        let palette = &self.look.palette;
        let found = self.found(state, term);
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let cursor = content.cursor;
        let steady = !term.cursor_style().blinking || !self.focused;
        let cursor_visible = cursor.shape != CursorShape::Hidden && (self.blink || steady);
        let block = self.focused && cursor_visible && cursor.shape == CursorShape::Block;
        let found_bg = self.found_background();
        let backdrop = palette.query(content.colors, 257);
        let mut cursor_span = None;
        let tint = |indexed: &Indexed<&Cell>| {
            let point = indexed.point;
            let (mut fg, mut bg) = palette.cell(content.colors, indexed.cell, self.look.bold_bright);
            let mut bleeds = true;
            if content.selection.is_some_and(|range| range.contains_cell(indexed, cursor.point, cursor.shape)) {
                (bg, bleeds) = (palette.selection, false);
            } else if found.iter().any(|range| range.contains(&point)) {
                (bg, bleeds) = (found_bg, false);
            }
            if block && point == cursor.point {
                (fg, bg, bleeds) = (palette.cursor_text, palette.query(content.colors, 258), false);
            }
            (fg, bg, bleeds)
        };
        let cells: Vec<_> = content.display_iter.map(|indexed| (tint(&indexed), indexed)).collect();
        for ((_, bg, bleeds), indexed) in &cells {
            let cell = indexed.cell;
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let at = Span::new(
                (indexed.point.line.0 + offset) as usize,
                indexed.point.column.0,
                if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 },
            );
            painter.fill((*bg != backdrop).then_some((at, color(*bg, 1.0), *bleeds)));
        }
        painter.fill(None);
        for ((fg, ..), Indexed { point, cell }) in cells {
            let at = Span::new((point.line.0 + offset) as usize, point.column.0, 1);
            if at.column == 0
                && let Some(mark) = marks::at(term, point.line)
            {
                let tint =
                    if mark == Mark::Bookmark { self.look.bookmark } else { Color { a: 0.55, ..self.look.accent } };
                painter.gutter(at.row, tint);
            }
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let at = Span { width: if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 }, ..at };
            if cursor_visible && !block && point == cursor.point {
                cursor_span = Some((at, cursor.shape));
            }
            if cell.flags.contains(Flags::HIDDEN) {
                painter.flush();
                continue;
            }
            self.paint_glyph(painter, state, cell, at, fg);
            let hovered = state.hover.as_ref().is_some_and(|link| link.covers(point, cell));
            if cell.flags.intersects(Flags::ALL_UNDERLINES) || hovered {
                let underline = cell.underline_color().map_or(fg, |tint| palette.resolve(content.colors, tint));
                let style = if hovered { Underline::Single } else { underline_style(cell.flags) };
                painter.underline(at, style, color(underline, 1.0));
            }
            if cell.flags.contains(Flags::STRIKEOUT) {
                painter.strike(at, color(fg, 1.0));
            }
        }
        painter.fill(None);
        painter.flush();
        cursor_span
    }

    fn paint_glyph(&self, painter: &mut Painter<'_>, state: &State, cell: &Cell, at: Span, fg: Rgb) {
        let (ink, font) = (color(fg, 1.0), self.look.fonts.styled(cell.flags));
        let zerowidth = cell.zerowidth().filter(|marks| !marks.is_empty());
        if painter.symbol(at, cell.c, ink) {
            return;
        }
        let plain = cell.c.is_ascii() && !cell.c.is_ascii_control() || joins(&state.joined, cell);
        if plain && zerowidth.is_none() && at.width == 1 {
            painter.glyph(at, cell.c, ink, font);
        } else if cell.c != ' ' {
            painter.flush();
            let mut content = cell.c.to_string();
            content.extend(zerowidth.into_iter().flatten());
            painter.text(content, at, ink, font, false);
        }
    }

    pub(super) fn paint_cursor(&self, painter: &mut Painter<'_>, at: Span, shape: CursorShape, cursor: Rgb) {
        let caret = match shape {
            CursorShape::Beam => Caret::Beam,
            CursorShape::Underline => Caret::Underline,
            _ => Caret::Block,
        };
        painter.caret(at, caret, color(cursor, 1.0), self.focused && caret != Caret::Block);
    }

    fn found(&self, state: &State, term: &Term<Listener>) -> Vec<Match> {
        let Some(pattern) = self.find.filter(|pattern| !pattern.is_empty()) else { return Vec::new() };
        let mut cache = state.find.borrow_mut();
        if cache.as_ref().is_none_or(|(cached, _)| cached != pattern) {
            *cache = Some((pattern.to_string(), RegexSearch::new(pattern).ok()));
        }
        let Some((_, Some(regex))) = cache.as_mut() else { return Vec::new() };
        let offset = term.grid().display_offset() as i32;
        let start = GridPoint::new(Line(-offset), Column(0));
        let end = GridPoint::new(Line(term.screen_lines() as i32 - 1 - offset), term.last_column());
        RegexIter::new(start, end, Direction::Right, term, regex).take(500).collect()
    }
}

const LETTERS: [std::ops::RangeInclusive<char>; 3] =
    ['\u{a1}'..='\u{24f}', '\u{370}'..='\u{3ff}', '\u{400}'..='\u{52f}'];

fn letters() -> impl Iterator<Item = char> {
    LETTERS.into_iter().flatten().filter(|c| c.is_alphabetic())
}

pub(super) fn joined(font: Font) -> Vec<bool> {
    use iced::advanced::graphics::text::{cosmic_text, font_system, to_attributes};
    let text: String = std::iter::once('M').chain(letters()).collect();
    let mut system = font_system().write().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut buffer = cosmic_text::Buffer::new(system.raw(), cosmic_text::Metrics::new(16.0, 16.0));
    buffer.set_wrap(system.raw(), cosmic_text::Wrap::None);
    buffer.set_text(system.raw(), &text, &to_attributes(font), cosmic_text::Shaping::Basic, None);
    buffer.shape_until_scroll(system.raw(), false);
    let mut joined = vec![false; index(*LETTERS[2].end()).map_or(0, |last| last + 1)];
    for run in buffer.layout_runs() {
        let Some(width) = run.glyphs.first().map(|glyph| glyph.w) else { continue };
        for glyph in run.glyphs.iter().filter(|glyph| glyph.glyph_id != 0 && (glyph.w - width).abs() < 0.01) {
            if let Some(at) = text[glyph.start..].chars().next().and_then(index) {
                joined[at] = true;
            }
        }
    }
    joined
}

fn index(c: char) -> Option<usize> {
    (c as usize).checked_sub(*LETTERS[0].start() as usize)
}

fn joins(joined: &[Vec<bool>; 4], cell: &Cell) -> bool {
    let style = usize::from(cell.flags.contains(Flags::BOLD)) + 2 * usize::from(cell.flags.contains(Flags::ITALIC));
    index(cell.c).and_then(|at| joined[style].get(at)).copied().unwrap_or(false)
}

const fn underline_style(flags: Flags) -> Underline {
    if flags.contains(Flags::DOUBLE_UNDERLINE) {
        Underline::Double
    } else if flags.contains(Flags::UNDERCURL) {
        Underline::Curl
    } else if flags.contains(Flags::DOTTED_UNDERLINE) {
        Underline::Dotted
    } else if flags.contains(Flags::DASHED_UNDERLINE) {
        Underline::Dashed
    } else {
        Underline::Single
    }
}
