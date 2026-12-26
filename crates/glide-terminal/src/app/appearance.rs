use std::time::{Duration, Instant};

use glide_sdk::Paint;
use glide_sdk::look::Look as ShellLook;
use glide_sdk::theme::motion;
use iced::Task;

use super::{App, Message};
use crate::config::{self, Preferences};
use crate::profile::Profile;
use crate::session::PaneId;
use crate::terminal::{Flash, Fonts, Look};

pub(super) const BLINK: Duration = Duration::from_millis(530);
pub(super) const BLINK_REST: Duration = Duration::from_secs(10);

impl App {
    pub(super) fn make_default(&mut self) -> Task<Message> {
        self.dismiss_menu();
        if let Some(profile) = self.tab().map(|tab| tab.profile) {
            let mut prefs = self.prefs.clone();
            prefs.profile = profile;
            let saving = prefs.clone();
            let (sender, receiver) = iced::futures::channel::oneshot::channel();
            let spawned = std::thread::Builder::new().name("glide-terminal-prefs".into()).spawn(move || {
                let _ = sender.send(config::save(&saving).map_err(|error| error.to_string()));
            });
            drop(spawned);
            return Task::perform(
                async move { receiver.await.unwrap_or_else(|_| Err(String::from("cancelled"))) },
                move |result| Message::DefaultSaved(Box::new(prefs), result),
            );
        }
        Task::none()
    }

    #[must_use]
    pub fn look(&self, profile: Profile) -> Look {
        Look {
            palette: profile.palette(&self.paint.tokens),
            fonts: self.fonts(),
            bold_bright: self.prefs.bold_bright,
            accent: self.paint.acc_bg(),
            bookmark: self.paint.warn(),
        }
    }

    #[must_use]
    pub fn fonts(&self) -> Fonts {
        Fonts {
            regular: self.font,
            size: (self.prefs.font_size + self.zoom).clamp(6.0, 48.0),
            line_height: self.prefs.line_height,
        }
    }

    #[must_use]
    pub fn iced_theme(&self) -> iced::Theme {
        self.paint.iced_theme()
    }

    #[must_use]
    pub fn flash(&self, id: PaneId) -> Option<(Flash, f32)> {
        let duration = motion::t3().max(Duration::from_millis(1));
        let (at, kind) = self.flashes.get(&id)?;
        let left = 1.0 - (at.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
        (left > 0.0).then_some((*kind, left))
    }

    #[must_use]
    pub fn reveal(opened: Instant) -> f32 {
        let duration = motion::t2();
        if duration.is_zero() {
            return 1.0;
        }
        motion::E_OUT.ease((opened.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0))
    }

    pub(super) fn animating(&self) -> bool {
        let opening = |opened: Instant| opened.elapsed() < motion::t2();
        self.flashes.values().any(|(at, _)| at.elapsed() < motion::t3())
            || self.notice.as_ref().is_some_and(|(_, at)| opening(*at))
            || self.menu.as_ref().is_some_and(|menu| menu.reveal.is_animating(motion::t2()))
            || self.confirm.as_ref().is_some_and(|confirm| opening(confirm.opened))
            || self.closing_confirm.as_ref().is_some_and(|confirm| confirm.reveal.is_animating(motion::t2()))
    }

    #[must_use]
    pub(crate) fn blink_visible(&self) -> bool {
        !self.window.focused
            || motion::is_disabled()
            || self.typed.elapsed() >= BLINK_REST
            || (self.typed.elapsed().as_millis() / BLINK.as_millis()).is_multiple_of(2)
    }

    pub(super) fn apply_prefs(&mut self, prefs: Preferences) {
        if prefs == self.prefs {
            return;
        }
        if prefs.profile != self.prefs.profile {
            let previous = self.prefs.profile;
            for tab in self.tabs.iter_mut().filter(|tab| tab.profile == previous) {
                tab.profile = prefs.profile;
            }
        }
        if prefs.font_family != self.prefs.font_family {
            self.font = family(&prefs);
        }
        crate::login_env::set_enabled(prefs.login_environment);
        self.prefs = prefs;
        let options = self.prefs.term_config();
        for tab in &self.tabs {
            for (_, pane) in tab.panes.iter() {
                pane.term.lock().set_options(options.clone());
            }
        }
    }

    pub fn follow_look(&mut self, look: &ShellLook, paint: Paint) {
        self.paint = paint;
        self.lang = look.lang();
        self.sounds = look.sounds;
        self.shell_look = look.clone();
        self.sync_tabs();
    }
}

pub(super) fn family(prefs: &Preferences) -> iced::Font {
    prefs.font_family.as_deref().and_then(glide_sdk::theme::installed_monospace).unwrap_or(crate::MONO)
}
