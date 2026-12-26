use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Boundary, Direction, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::search::{Match, RegexSearch};
use iced::Task;
use iced::widget::operation;

use super::{App, Command, FIND_ID, Message, Tab};
use crate::find;
use crate::session::{self, Pane, PaneId};

static SEARCH_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub struct Find {
    pub query: String,
    pub case: bool,
    pub pattern: String,
    regex: Option<RegexSearch>,
    pub(super) current: Option<Match>,
    pub total: usize,
    pub index: usize,
    pub counting: bool,
    pub(super) generation: u64,
    latest: Arc<AtomicU64>,
    pub(super) pane: Option<PaneId>,
    pub(super) revision: u64,
}

impl Drop for Find {
    fn drop(&mut self) {
        self.latest.store(0, Ordering::Release);
    }
}

impl Find {
    fn count(&mut self, pane: &Pane, target: find::Target) -> Task<Message> {
        let Some(regex) = self.regex.clone() else { return Task::none() };
        self.generation = SEARCH_ID.fetch_add(1, Ordering::Relaxed);
        self.latest.store(self.generation, Ordering::Relaxed);
        self.counting = true;
        let job = find::Job {
            generation: self.generation,
            latest: Arc::clone(&self.latest),
            term: Arc::clone(&pane.term),
            regex,
            target,
            revision: Arc::clone(&pane.revision),
            expected_revision: self.revision,
        };
        Task::perform(find::spawn(job), |outcome| Message::Found(outcome.ok()))
    }
}

impl App {
    pub(super) fn open_find(&mut self) -> Task<Message> {
        if self.find.is_none() {
            let mut find = Find::default();
            find.pane = self.focused().map(|pane| pane.id);
            self.find = Some(find);
        }
        Task::batch([operation::focus(FIND_ID), operation::select_all(FIND_ID)])
    }

    pub(super) fn find_selection(&mut self) -> Task<Message> {
        let selected = self.focused().and_then(|pane| pane.term.lock().selection_to_string());
        if let Some(query) = selected.filter(|text| !text.trim().is_empty() && !text.contains('\n')) {
            let focus = self.command(Command::Find);
            if let Some(find) = &mut self.find {
                find.query = query;
            }
            return Task::batch([focus, self.rebuild_find()]);
        }
        Task::none()
    }

    pub(super) fn on_find(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::FindInput(query) => {
                if let Some(find) = &mut self.find {
                    find.query = query;
                }
                return self.rebuild_find();
            }
            Message::FindSubmit => {
                return self.command(if self.modifiers.shift() { Command::FindDown } else { Command::FindUp });
            }
            Message::FindCase => {
                if let Some(find) = &mut self.find {
                    find.case = !find.case;
                }
                return self.rebuild_find();
            }
            Message::Found(Some(outcome)) => self.found(outcome),
            Message::Found(None) => {}
            _ => self.find = None,
        }
        Task::none()
    }

    pub(super) fn rebuild_find(&mut self) -> Task<Message> {
        if let Some(pane) = self.focused() {
            pane.term.lock().selection = None;
        }
        let Some(find) = &mut self.find else { return Task::none() };
        let flag = if find.case { "(?-i)" } else { "(?i)" };
        find.pattern = if find.query.is_empty() { String::new() } else { format!("{flag}{}", escape(&find.query)) };
        find.regex = (!find.query.is_empty()).then(|| RegexSearch::new(&find.pattern).ok()).flatten();
        find.current = None;
        find.total = 0;
        find.index = 0;
        find.counting = false;
        find.generation = SEARCH_ID.fetch_add(1, Ordering::Relaxed);
        find.latest.store(find.generation, std::sync::atomic::Ordering::Relaxed);
        self.find_step(Direction::Left)
    }

    pub(super) fn find_step(&mut self, direction: Direction) -> Task<Message> {
        let Some(pane) = self.tabs.get(self.active).and_then(Tab::focused) else { return Task::none() };
        let Some(find) = &mut self.find else { return Task::none() };
        let Some(regex) = &mut find.regex else { return Task::none() };
        if find.pane != Some(pane.id) {
            return Task::none();
        }
        let revision = pane.revision.load(Ordering::Acquire);
        if find.revision != revision {
            find.current = None;
        }
        find.revision = revision;
        let mut term = pane.term.lock();
        let origin = match (&find.current, direction) {
            (Some(found), Direction::Right) => found.end().add(&*term, Boundary::None, 1),
            (Some(found), Direction::Left) => found.start().sub(&*term, Boundary::None, 1),
            (None, _) => GridPoint::new(term.bottommost_line(), term.last_column()),
        };
        let near = term.screen_lines() * 2;
        let ahead = |found: &Match| match direction {
            Direction::Right => *found.start() >= origin,
            Direction::Left => *found.start() <= origin,
        };
        let target = match term.search_next(regex, origin, direction, Side::Left, Some(near)).filter(ahead) {
            Some(found) => {
                select(&mut term, &found);
                find.current = Some(found.clone());
                find::Target::Current(found)
            }
            None => find::Target::Seek(origin, direction),
        };
        drop(term);
        find.count(pane, target)
    }

    pub(super) fn find_outdated(&self) -> bool {
        self.find.as_ref().is_some_and(|find| {
            find.regex.is_some()
                && (find.counting || find.current.is_none())
                && self.focused().is_some_and(|pane| {
                    find.pane == Some(pane.id) && find.revision != pane.revision.load(Ordering::Acquire)
                })
        })
    }

    pub(super) fn retry_find(&mut self) -> Task<Message> {
        if !self.find_outdated() {
            return Task::none();
        }
        let Some(pane) = self.tabs.get(self.active).and_then(Tab::focused) else { return Task::none() };
        let Some(find) = &mut self.find else { return Task::none() };
        let Some(current) = find.current.clone() else { return self.find_step(Direction::Left) };
        find.revision = pane.revision.load(Ordering::Acquire);
        let term = pane.term.lock();
        let shown = term.selection.as_ref().and_then(|selection| selection.to_range(&term));
        drop(term);
        let current = shown.map_or(current, |range| range.start..=range.end);
        find.current = Some(current.clone());
        find.count(pane, find::Target::Current(current))
    }

    fn found(&mut self, outcome: find::Outcome) {
        let Some(pane) = self.tabs.get(self.active).and_then(Tab::focused) else { return };
        let Some(find) = self.find.as_mut().filter(|find| {
            find.generation == outcome.generation
                && find.pane == Some(pane.id)
                && outcome.revision == pane.revision.load(Ordering::Acquire)
        }) else {
            return;
        };
        find.counting = false;
        find.total = outcome.total;
        find.index = outcome.index;
        if let Some(found) = outcome.found {
            select(&mut pane.term.lock(), &found);
            find.current = Some(found);
        } else if outcome.total == 0 {
            find.current = None;
        }
    }
}

#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn select(term: &mut alacritty_terminal::term::Term<session::Listener>, found: &Match) {
    let mut selection = Selection::new(SelectionType::Simple, *found.start(), Side::Left);
    selection.update(*found.end(), Side::Right);
    term.selection = Some(selection);
    term.scroll_to_point(*found.start());
}
