use alacritty_terminal::index::Direction;
use glide_sdk::overlay::ringed;
use glide_sdk::theme::{R2, R3, SP2, SP3, TextStyle, component, motion};
use glide_sdk::widget::{button, grid, palette_swatch, preview_card, text};
use glide_sdk::window::Action as WindowAction;
use glide_sdk::{Paint, Tone};
use iced::widget::{Space, column, row};
use iced::{Element, Fill, Size};

use super::HEADER;
use crate::app::{App, Command, Menu, MenuKind, Message, shortcut_label};
use crate::i18n::Key;
use crate::marks::Mark;
use crate::profile::{Profile, color};

const MENU_WIDTH: f32 = 264.0;
const SWATCH: Size = Size::new(96.0, 44.0);

type MenuItem = glide_sdk::menu::Item<Message>;

fn entry(app: &App, key: Key, command: Command, enabled: bool) -> MenuItem {
    let item = MenuItem::action(key.text(app.lang), Message::Command(command)).enabled(enabled);
    match shortcut_label(command) {
        Some(chord) => item.shortcut(chord),
        None => item,
    }
}

#[must_use]
pub fn menu_items(app: &App, kind: &MenuKind) -> Vec<MenuItem> {
    let separator = MenuItem::separator;
    match kind {
        MenuKind::Window => vec![
            MenuItem::action(Key::Maximize.text(app.lang), Message::Window(WindowAction::ToggleMaximize)),
            MenuItem::action(Key::Minimize.text(app.lang), Message::Window(WindowAction::Minimize)),
            entry(app, Key::CloseWindow, Command::CloseWindow, true),
        ],
        MenuKind::Options => vec![
            entry(app, Key::NewWindow, Command::NewWindow, true),
            entry(app, Key::NewTab, Command::NewTab, true),
            entry(app, Key::SplitDown, Command::SplitDown, true),
            entry(app, Key::SplitRight, Command::SplitRight, true),
            separator(),
            entry(app, Key::Find, Command::Find, true),
            entry(app, Key::OpenHints, Command::Hints, true),
            entry(app, Key::ExportText, Command::Export, true),
            entry(app, Key::ClearScrollback, Command::ClearScrollback, true),
            entry(app, Key::Reset, Command::Reset, true),
            separator(),
            entry(app, Key::MarkLine, Command::Mark(Mark::Line), true),
            entry(app, Key::Bookmark, Command::Mark(Mark::Bookmark), true),
            entry(app, Key::PreviousMark, Command::Jump(Direction::Left, false), true),
            entry(app, Key::NextMark, Command::Jump(Direction::Right, false), true),
            separator(),
            entry(app, Key::Profiles, Command::Profiles, true).cascades(),
            MenuItem::stepper(
                Key::FontSize.text(app.lang),
                format!("{:.0}", app.fonts().size),
                Some(Message::Command(Command::Smaller)),
                Some(Message::Command(Command::Bigger)),
            ),
            entry(app, Key::FullScreen, Command::FullScreen, true),
            separator(),
            entry(app, Key::Shortcuts, Command::Shortcuts, true),
        ],
        MenuKind::Context(link) => {
            let selection = app
                .focused()
                .is_some_and(|pane| pane.term.lock().selection.as_ref().is_some_and(|selection| !selection.is_empty()));
            let mut items = vec![
                entry(app, Key::Copy, Command::Copy, selection),
                entry(app, Key::Paste, Command::Paste, true),
                entry(app, Key::SelectAll, Command::SelectAll, true),
            ];
            if app.man_topic().is_some() {
                items.extend([separator(), entry(app, Key::ManPage, Command::ManPage, true)]);
            }
            if let Some(link) = link {
                items.extend([
                    separator(),
                    MenuItem::action(Key::OpenLink.text(app.lang), Message::Open(link.clone())),
                    MenuItem::action(Key::CopyLink.text(app.lang), Message::CopyText(link.clone())),
                ]);
            }
            items.extend([
                separator(),
                entry(app, Key::SplitDown, Command::SplitDown, true),
                entry(app, Key::SplitRight, Command::SplitRight, true),
                entry(app, Key::ClosePane, Command::ClosePane, true),
                separator(),
                entry(app, Key::ClearScrollback, Command::ClearScrollback, true),
                entry(app, Key::Profiles, Command::Profiles, true).cascades(),
            ]);
            items
        }
        MenuKind::Profiles => Vec::new(),
    }
}

pub fn menu_actions(app: &App, kind: &MenuKind) -> Vec<Message> {
    if *kind == MenuKind::Profiles {
        let mut actions: Vec<_> =
            Profile::ALL.into_iter().map(|profile| Message::Command(Command::SetProfile(profile))).collect();
        if app.tab().is_some_and(|tab| tab.profile != app.prefs.profile) {
            actions.push(Message::Command(Command::MakeDefault));
        }
        return actions;
    }
    menu_items(app, kind).iter().flat_map(|item| item.messages().into_iter().cloned()).collect()
}

fn selected_command(app: &App) -> Option<Command> {
    let menu = app.menu.as_ref()?;
    match menu_actions(app, &menu.kind).get(menu.selected?)? {
        Message::Command(command) => Some(*command),
        _ => None,
    }
}

fn swatch(app: &App, paint: &Paint, profile: Profile, current: bool, selected: bool) -> Element<'static, Message> {
    let palette = profile.palette(&paint.tokens);
    let accents = [1, 2, 3, 4].map(|index| color(palette.ansi[index], paint.alpha));
    let background = color(palette.background, paint.alpha);
    let sample =
        palette_swatch(paint, background, color(palette.foreground, paint.alpha), &accents, crate::MONO, SWATCH);
    let mut name = profile.name().to_string();
    if profile == app.prefs.profile {
        name = format!("{name} · {}", Key::DefaultProfile.text(app.lang));
    }
    let name = glide_sdk::widget::elide_end(&name, SWATCH.width, TextStyle { weight: 600, ..TextStyle::CAP });
    let card = preview_card(paint, sample, name, current, Some(Message::Command(Command::SetProfile(profile))));
    iced::widget::container(ringed(paint, card, R3, selected)).center_x(Fill).into()
}

fn profiles(app: &App, paint: &Paint) -> (Element<'static, Message>, Size) {
    use glide_sdk::theme::SP1;
    use glide_sdk::widget::RING;
    let current = app.tab().map_or(app.prefs.profile, |tab| tab.profile);
    let picked = selected_command(app);
    let cells = Profile::ALL
        .iter()
        .map(|profile| swatch(app, paint, *profile, *profile == current, picked == Some(Command::SetProfile(*profile))))
        .collect();
    let selected = picked == Some(Command::MakeDefault);
    let make_default = (current != app.prefs.profile).then_some(Message::Command(Command::MakeDefault));
    let make_default = button(paint, Key::MakeDefault.text(app.lang), Tone::Neutral, make_default);
    let title = text(Key::Profiles.text(app.lang).trim_end_matches('…').to_string(), TextStyle::HEAD);
    let footer = row![Space::new().width(Fill), ringed(paint, make_default, R2, selected)];
    let body = column![title, grid(cells, 3, SP2), footer].spacing(SP3).padding(SP2);
    let rows = Profile::ALL.len().div_ceil(3) as f32;
    let cell = Size::new(
        SWATCH.width + 2.0 * (SP1 + RING),
        SWATCH.height + 2.0 * (SP1 + RING) + SP1 + 2.0 + TextStyle::CAP.line_height_px,
    );
    let width = 3.0 * cell.width + 2.0 * SP2 + 2.0 * SP2 + 2.0;
    let height = TextStyle::HEAD.line_height_px
        + rows * cell.height
        + (rows - 1.0) * SP2
        + component::CONTROL
        + 2.0 * RING
        + 2.0 * SP3
        + 2.0 * SP2
        + 2.0 * SP1
        + 2.0;
    (body.into(), Size::new(width, height))
}

fn menu_rows(app: &App, paint: &Paint, menu: &Menu) -> (Vec<Element<'static, Message>>, Size) {
    use glide_sdk::menu::{self, Event};
    let items = menu_items(app, &menu.kind);
    let mut first = Vec::with_capacity(items.len());
    let mut owner = Vec::new();
    for (row, item) in items.iter().enumerate() {
        let count = item.messages().len();
        first.push((count > 0).then_some(owner.len()));
        owner.extend(std::iter::repeat_n(row, count));
    }
    let selected = menu.selected.and_then(|at| owner.get(at).copied());
    let size = Size::new(menu::width(&items, MENU_WIDTH), menu::height(&items));
    let rows = menu::rows(paint, &items, selected)
        .into_iter()
        .zip(&items)
        .zip(first)
        .map(|((row, item), first)| {
            let messages: Vec<Message> = item.messages().into_iter().cloned().collect();
            row.map(move |event| match event {
                Event::Hovered(_) => first.map_or(Message::Frame, Message::MenuHovered),
                Event::Picked(_) => messages.first().cloned().unwrap_or(Message::Frame),
                Event::Stepped(_, more) => {
                    messages.get(usize::from(more)).or(messages.first()).cloned().unwrap_or(Message::Frame)
                }
                Event::Swatched(_, at) => messages.get(at).cloned().unwrap_or(Message::Frame),
                Event::Dismiss => Message::Dismiss,
            })
        })
        .collect();
    (rows, size)
}

pub(super) fn menu_layer<'a>(app: &'a App, menu: &'a Menu) -> Element<'a, Message> {
    let progress = menu.reveal.value(motion::t2()) as f32;
    let paint = app.paint.faded(progress);
    let (rows, size) = match &menu.kind {
        MenuKind::Profiles => {
            let (body, size) = profiles(app, &paint);
            (vec![body], size)
        }
        _ => menu_rows(app, &paint, menu),
    };
    let window = app.window.size;
    let (anchor, may_flip) = match menu.kind {
        MenuKind::Context(_) | MenuKind::Window => (menu.at, true),
        _ => (iced::Point::new(window.width - size.width - 8.0, HEADER - 2.0), false),
    };
    let (at, size) = glide_sdk::menu::place(anchor, size.height, size.width, window, may_flip);
    glide_sdk::menu::layer(&paint, rows, at, size, progress, Some(Message::Dismiss))
}
