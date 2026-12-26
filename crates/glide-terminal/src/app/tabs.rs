use std::path::Path;

use iced::widget::pane_grid;

use super::{App, home};
use crate::config;
use crate::i18n::{Key as Text, Lang};
use crate::profile::Profile;
use crate::session::{Context, Launch, Pane, PaneId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabId(pub(crate) u64);

pub struct Tab {
    pub id: TabId,
    pub panes: pane_grid::State<Pane>,
    pub focus: pane_grid::Pane,
    pub profile: Profile,
    pub bell: bool,
    pub activity: bool,
    pub hint: String,
}

impl Tab {
    #[must_use]
    pub fn focused(&self) -> Option<&Pane> {
        self.panes.get(self.focus)
    }

    #[must_use]
    pub fn context(&self) -> &Context {
        let focused = self.focused().map(|pane| &pane.context).filter(|context| **context != Context::Local);
        focused
            .or_else(|| self.panes.iter().map(|(_, pane)| &pane.context).find(|context| context.root()))
            .or_else(|| self.panes.iter().map(|(_, pane)| &pane.context).find(|context| **context != Context::Local))
            .unwrap_or(&Context::Local)
    }

    pub(super) fn listen(&self, id: PaneId) {
        if let Some((_, pane)) = self.panes.iter().find(|(_, pane)| pane.id == id) {
            pane.listen();
        }
    }

    pub(super) fn describe(&mut self, lang: Lang) {
        let process = self.focused().map(|pane| pane.process.clone()).unwrap_or_default();
        self.hint = match self.context() {
            Context::Local => String::new(),
            Context::Elevated => format!("{} · {process}", Text::Elevated.text(lang)),
            remote @ Context::Remote { .. } => format!("SSH · {}", remote.address().unwrap_or_default()),
        };
    }

    pub(super) fn handle(&self, id: PaneId) -> Option<pane_grid::Pane> {
        self.panes.iter().find(|(_, pane)| pane.id == id).map(|(handle, _)| *handle)
    }
}

impl App {
    pub(super) fn sync_tabs(&mut self) {
        for tab in &mut self.tabs {
            tab.describe(self.lang);
        }
        if let Some(tab) = self.tab() {
            tab.panes.iter().for_each(|(_, pane)| pane.listen());
        }
        self.publish_tabs();
    }

    pub(super) fn pane(&self, id: PaneId) -> Option<&Pane> {
        let (index, handle) = self.locate(id)?;
        self.tabs[index].panes.get(handle)
    }

    pub(super) fn focus_pane(&mut self, id: PaneId) {
        if let Some((index, handle)) = self.locate(id) {
            self.tabs[index].focus = handle;
        }
    }

    pub(super) fn open_man_page(&mut self) {
        if let Some(topic) = self.man_topic() {
            let launch = Launch { command: Some(("man".into(), vec![topic])), directory: self.here().directory };
            self.open_tab(&launch);
            if let Some(tab) = self.tab_mut() {
                tab.profile = Profile::ManPage;
            }
        }
    }

    #[must_use]
    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub(super) fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    #[must_use]
    pub fn focused(&self) -> Option<&Pane> {
        self.tab()?.focused()
    }

    pub(super) fn locate(&self, id: PaneId) -> Option<(usize, pane_grid::Pane)> {
        self.tabs.iter().enumerate().find_map(|(index, tab)| tab.handle(id).map(|handle| (index, handle)))
    }

    pub(super) fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        let (index, handle) = self.locate(id)?;
        self.tabs[index].panes.get_mut(handle)
    }

    #[must_use]
    pub fn title(&self) -> String {
        let Some(pane) = self.focused() else { return Text::AppName.text(self.lang).to_string() };
        let label = pane.title.clone().filter(|title| !title.trim().is_empty()).unwrap_or_else(|| {
            let directory = directory_label(pane.directory.as_deref());
            if pane.process.is_empty() { directory } else { format!("{directory} — {}", pane.process) }
        });
        format!("{label} — {}×{}", pane.cells.columns, pane.cells.lines)
    }

    #[must_use]
    pub fn tab_title(&self, tab: &Tab) -> String {
        let Some(pane) = tab.focused() else { return String::new() };
        if let Some(title) = pane.title.as_deref().filter(|title| !title.trim().is_empty()) {
            return title.to_string();
        }
        if let Some(address) = pane.context.short_address() {
            return address;
        }
        if pane.busy { pane.process.clone() } else { directory_label(pane.directory.as_deref()) }
    }

    pub(super) fn spawn(&mut self, launch: &Launch) -> Option<Pane> {
        let bus = self.bus.as_ref()?;
        let id = PaneId(self.next_id);
        self.next_id += 1;
        match Pane::spawn(id, bus, launch, self.prefs.term_config()) {
            Ok(pane) => {
                self.error = None;
                Some(pane)
            }
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    pub(super) fn here(&self) -> Launch {
        Launch {
            command: self.prefs.shell.clone().map(|shell| config::shell_command(&shell).unwrap_or((shell, Vec::new()))),
            directory: self.focused().and_then(|pane| pane.directory.clone()).or_else(home),
        }
    }

    pub(super) fn open_tab(&mut self, launch: &Launch) {
        let Some(pane) = self.spawn(launch) else { return };
        let (panes, focus) = pane_grid::State::new(pane);
        let profile = self.tab().map_or(self.prefs.profile, |tab| tab.profile);
        let index = if self.tabs.is_empty() { 0 } else { self.active + 1 };
        let tab =
            Tab { id: TabId(self.next_id), panes, focus, profile, bell: false, activity: false, hint: String::new() };
        self.tabs.insert(index, tab);
        self.next_id += 1;
        self.active = index;
    }

    pub(super) fn split(&mut self, axis: pane_grid::Axis) {
        let launch = self.here();
        let Some(pane) = self.spawn(&launch) else { return };
        if let Some(tab) = self.tab_mut()
            && let Some((handle, _)) = tab.panes.split(axis, tab.focus, pane)
        {
            tab.focus = handle;
        }
    }

    pub(super) fn select(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.hint_mode = None;
            self.active = index;
            self.tabs[index].bell = false;
            self.tabs[index].activity = false;
            self.find = None;
        }
    }

    pub(super) fn move_tab(&mut self, from: usize, to: usize) {
        let to = to.min(self.tabs.len().saturating_sub(1));
        if from != to && from < self.tabs.len() {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to, tab);
            self.active = to;
        }
    }
}

#[must_use]
pub(crate) fn directory_label(directory: Option<&Path>) -> String {
    let Some(directory) = directory else { return String::new() };
    if home().as_deref() == Some(directory) {
        return "~".to_string();
    }
    directory.file_name().map_or_else(|| directory.display().to_string(), |name| name.to_string_lossy().into_owned())
}
