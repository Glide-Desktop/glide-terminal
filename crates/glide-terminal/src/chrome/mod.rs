mod menus;
#[cfg(test)]
mod tests;

use glide_sdk::overlay::toast_pill;
use glide_sdk::theme::{R3, SP2, SP3, TextStyle, motion};
use glide_sdk::widget::{
    Icon, Severity, Wrapping, empty_state, icon_button, pane, separator as rule, split_view, status_badge, text,
    tooltip,
};
use glide_sdk::window::resize_handles;
use iced::border::Radius;
use iced::widget::{Space, column, container, pane_grid, row, text_input};
use iced::{Alignment, Color, Element, Fill, Padding, Rectangle, Size};

use crate::app::{App, Command, Confirm, FIND_ID, MenuKind, Message};
use crate::i18n::Key;
use crate::profile::color;
use crate::session::Context;
use crate::terminal::Terminal;

pub use menus::menu_actions;
use menus::menu_layer;

pub const HEADER: f32 = glide_sdk::window::HEADER;
const FIND_WIDTH: f32 = 520.0;
const PANE_MIN: f32 = 50.0;

fn header(app: &App) -> Element<'_, Message> {
    let window = app.window;
    let controls = window.controls_paint(&app.paint);
    let options_open =
        app.menu.as_ref().is_some_and(|menu| matches!(menu.kind, MenuKind::Options | MenuKind::Profiles));
    let new_tab = Some(Message::Command(Command::NewTab));
    let options = Some(Message::Command(Command::Options));
    let several = app.tabs.len() > 1;
    let center = glide_sdk::widget::swapped(several, None, if several { tab_bar(app) } else { context_title(app) });
    let header = glide_sdk::window::Header::new("")
        .labels(Key::Maximize.text(app.lang), Key::CloseWindow.text(app.lang))
        .height(HEADER)
        .context(Message::HeaderMenu)
        .center(center)
        .trailing(icon_button(&controls, Icon::Plus, Key::NewTab.text(app.lang), new_tab, false))
        .trailing(icon_button(&controls, Icon::More, Key::Options.text(app.lang), options, options_open));
    glide_sdk::window::header(&app.paint, &window, header, Message::Window, Message::Command(Command::CloseWindow), 0.0)
}

fn lead(context: &Context) -> Option<(Icon, Severity)> {
    let severity = if context.root() { Severity::Danger } else { Severity::Accent };
    match context {
        Context::Local => None,
        Context::Elevated => Some((Icon::Shield, severity)),
        Context::Remote { .. } => Some((Icon::Server, severity)),
    }
}

fn context_title(app: &App) -> Element<'_, Message> {
    let paint = app.paint;
    let mut title = row![].spacing(SP2).align_y(Alignment::Center);
    if let Some(tab) = app.tab() {
        let context = tab.context();
        let label = match context {
            Context::Local => None,
            Context::Elevated => Some(String::from("root")),
            remote @ Context::Remote { .. } => remote.short_address().map(|address| format!("ssh · {address}")),
        };
        if let (Some(label), Some((_, severity))) = (label, lead(context)) {
            title = title.push(tooltip(&paint, status_badge(&paint, label, severity), &tab.hint));
        }
    }
    let color = if app.window.focused { paint.fg_1() } else { paint.fg_3() };
    title = title.push(text(app.title(), TextStyle::WIN_TITLE).color(color).wrapping(Wrapping::None));
    container(title).center_x(Fill).center_y(HEADER).clip(true).into()
}

fn tab_bar(app: &App) -> Element<'_, Message> {
    use glide_sdk::widget::{Mark, Tab, tab_strip};
    let tabs = app
        .tabs
        .iter()
        .map(|tab| {
            let mark = if tab.bell {
                Mark::Alert
            } else if tab.activity {
                Mark::Dot
            } else {
                Mark::None
            };
            let mut item = Tab::new(tab.id.0, app.tab_title(tab)).mark(mark);
            if let Some((glyph, severity)) = lead(tab.context()) {
                item = item.lead(glyph, severity).hint(&tab.hint);
            }
            item
        })
        .collect();
    tab_strip(&app.paint, tabs, app.active)
        .height(HEADER)
        .bare()
        .on_select(Message::TabPressed)
        .hovered(app.hovered_tab, Message::TabHovered)
        .on_reorder(Message::TabMoved)
        .on_close(|index| Message::Command(Command::CloseTab(index)), Key::CloseTab.text(app.lang))
        .into()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FindView {
    query: String,
    case: bool,
    counting: bool,
    index: usize,
    total: usize,
}

pub(crate) fn find_view(app: &App) -> Option<FindView> {
    let find = app.find.as_ref()?;
    Some(FindView {
        query: find.query.clone(),
        case: find.case,
        counting: find.counting,
        index: find.index,
        total: find.total,
    })
}

fn find_bar<'a>(app: &'a App, find: &FindView, open: bool) -> Element<'a, Message> {
    let paint = app.paint;
    let input = text_input(Key::FindPlaceholder.text(app.lang), &find.query)
        .id(FIND_ID)
        .on_input(Message::FindInput)
        .on_submit(Message::FindSubmit);
    let count = if find.query.is_empty() {
        String::new()
    } else if find.counting && find.index == 0 {
        String::from("…")
    } else if find.total == 0 {
        Key::NoMatches.text(app.lang).to_string()
    } else {
        format!("{} / {}", find.index, find.total)
    };
    let width = (app.window.size.width - 2.0 * SP3 - 2.0 * SP2).clamp(0.0, FIND_WIDTH);
    let bar = glide_sdk::widget::find_bar(&paint, input)
        .narrow(width < FIND_WIDTH)
        .floating(width)
        .steps(
            (Message::Command(Command::FindUp), Key::FindPrevious.text(app.lang)),
            (Message::Command(Command::FindDown), Key::FindNext.text(app.lang)),
        )
        .toggle("Aa", Key::CaseSensitive.text(app.lang), find.case, Message::FindCase)
        .status(count, false)
        .done(Key::Done.text(app.lang), Message::FindClose);
    container(glide_sdk::anim::grow(open, bar))
        .width(Fill)
        .align_x(Alignment::End)
        .padding(Padding { top: HEADER + 1.0 + SP2, right: SP3, ..Padding::ZERO })
        .into()
}

#[must_use]
pub(crate) fn pane_at(app: &App, (x, y): (f32, f32)) -> Option<pane_grid::Pane> {
    let tab = app.tab()?;
    let top = HEADER + 1.0;
    let size = Size::new(app.window.size.width, (app.window.size.height - top).max(0.0));
    let point = iced::Point::new(x, y - top);
    tab.panes
        .layout()
        .pane_regions(1.0, PANE_MIN, size)
        .into_iter()
        .find(|(_, region)| region.contains(point))
        .map(|(pane, _)| pane)
}

fn corners(region: Rectangle) -> Radius {
    let bottom = region.y + region.height >= 0.999;
    let mut radius = Radius::default();
    if bottom && region.x <= 0.001 {
        radius = radius.bottom_left(R3);
    }
    if bottom && region.x + region.width >= 0.999 {
        radius = radius.bottom_right(R3);
    }
    radius
}

fn content(app: &App) -> Element<'_, Message> {
    let paint = app.paint;
    let bottom =
        if app.edge_to_edge() { Radius::default() } else { Radius::default().bottom_left(R3).bottom_right(R3) };
    let Some(tab) = app.tab() else {
        let palette = app.prefs.profile.palette(&paint.tokens);
        let notice: Element<'_, Message> = match &app.error {
            Some(error) => empty_state(&paint, Icon::Warning, Key::SpawnFailed.text(app.lang), error, None),
            None => Space::new().into(),
        };
        return pane(color(palette.background, palette.opacity), bottom, notice).into();
    };
    let look = app.look(tab.profile);
    let regions = tab.panes.layout().pane_regions(0.0, 0.0, Size::new(1.0, 1.0));
    let blink = app.blink_visible();
    let pattern = app.find.as_ref().map(|find| find.pattern.as_str());
    let target = app.drop_at.and_then(|at| pane_at(app, at));
    let grid = split_view(&paint, &tab.panes, |handle, pane, _| {
        let focused = handle == tab.focus;
        let terminal = Terminal::new(pane, look, app.pane_focused(pane.id))
            .blink(blink)
            .find(if focused { pattern } else { None })
            .hints(
                app.hint_mode
                    .as_ref()
                    .filter(|mode| mode.pane == pane.id)
                    .map(|mode| (mode.items.as_slice(), mode.typed.as_str())),
            )
            .flash(app.flash(pane.id))
            .drop_target(target == Some(handle))
            .corners(if app.edge_to_edge() {
                Radius::default()
            } else {
                regions.get(&handle).copied().map_or_else(Radius::default, corners)
            });
        pane_grid::Content::new(glide_sdk::widget::arriving(Element::from(terminal).map(Message::Terminal)))
    })
    .min_size(PANE_MIN)
    .on_click(Message::PaneClicked)
    .on_resize(6, Message::SplitResized);
    let backdrop = if tab.panes.len() > 1 { paint.divider() } else { Color::TRANSPARENT };
    pane(backdrop, bottom, grid).into()
}

fn dialog<'a>(app: &'a App, confirm: &'a Confirm) -> Element<'a, Message> {
    use glide_sdk::overlay::{dialog_buttons, dialog_card, modal};
    let progress = confirm.reveal.value(motion::t2()) as f32;
    let paint = app.paint.faded(progress);
    let body = format!("{}: {}.", Key::ConfirmBody.text(app.lang), confirm.processes.join(", "));
    let buttons = dialog_buttons(
        &paint,
        vec![
            (Key::Terminate.text(app.lang), glide_sdk::Tone::Danger, Some(Message::Confirm(true))),
            (Key::Cancel.text(app.lang), glide_sdk::Tone::Neutral, Some(Message::Confirm(false))),
        ],
        Some(usize::from(!confirm.accept_focused)),
    );
    let body = text(body, TextStyle::CALL).color(paint.fg_2()).into();
    let card = dialog_card(&paint, Key::ConfirmTitle.text(app.lang), Some(body), buttons, 380.0, app.window.size);
    modal(&paint, progress, card, None, R3)
}

pub fn view(app: &App) -> Element<'_, Message> {
    let paint = app.paint;
    let body = column![header(app), rule(&paint), content(app)];
    let mut layers: Vec<Element<'_, Message>> = vec![body.into()];
    if !app.edge_to_edge() {
        layers.push(resize_handles(Message::Window));
    }
    if let Some((find, open)) = app.find_hold.show(find_view(app).as_ref()) {
        layers.push(find_bar(app, &find, open));
    }
    if let Some(error) = app.error.as_ref().filter(|_| !app.tabs.is_empty()) {
        layers.push(toast_pill(&paint, 1.0, error, Some(paint.danger()), None, app.window.size));
    }
    if let Some((text, at)) = &app.notice {
        layers.push(toast_pill(&paint, App::reveal(*at), text, None, None, app.window.size));
    }
    if let Some(menu) = &app.menu {
        layers.push(menu_layer(app, menu));
    }
    if let Some(confirm) = app.confirm.as_ref().or(app.closing_confirm.as_ref()) {
        layers.push(dialog(app, confirm));
    }
    iced::widget::stack(layers).into()
}
