use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use iced::Task;

use super::{App, Message, home, local_uri_path};
use crate::i18n::Key as Text;
use crate::{export, hints};

impl App {
    pub(super) fn open_uri(&mut self, uri: &str) -> Task<Message> {
        self.dismiss_menu();
        match local_uri_path(uri) {
            Some(path) => reveal_or_open(path),
            None if hints::openable(uri) => open_detached("xdg-open", &[uri]),
            None => {}
        }
        Task::none()
    }

    pub(super) fn exported(&mut self, saved: Option<export::Saved>) {
        let lang = self.lang;
        self.notice = match saved {
            Some(export::Saved::Written(path)) => Some(format!("{} {}", Text::SavedTo.text(lang), path.display())),
            Some(export::Saved::Failed(error)) => Some(format!("{}: {error}", Text::SaveFailed.text(lang))),
            Some(export::Saved::Cancelled) | None => None,
        }
        .map(|text| (text, Instant::now()));
    }

    pub(super) fn export(&self) -> Task<Message> {
        if let Some(pane) = self.focused() {
            let request = export::Request {
                term: Arc::clone(&pane.term),
                title: Text::ExportText.text(self.lang).trim_end_matches('…').to_string(),
                name: Text::ExportName.text(self.lang).to_string(),
                folder: pane.directory.clone().or_else(home),
                revision: Arc::clone(&pane.revision),
            };
            return Task::perform(export::spawn(request), |saved| Message::Exported(saved.ok()));
        }
        Task::none()
    }

    pub(super) fn open_window(&self) {
        let directory = self.here().directory;
        if let Ok(exe) = std::env::current_exe() {
            let mut args = Vec::new();
            if let Some(directory) = directory {
                args.push(format!("--working-directory={}", directory.display()));
            }
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            open_detached(&exe.to_string_lossy(), &args);
        }
    }
}

pub(super) fn reveal_or_open(path: PathBuf) {
    let _ = std::thread::Builder::new().name("glide-terminal-reveal".into()).spawn(move || {
        let token = glide_sdk::system::launch_token().unwrap_or_default();
        if path.exists() && glide_app::integration::show_in_files(&path, &token).is_ok() {
            return;
        }
        if hints::openable_path(&path) {
            open_detached("xdg-open", &[&path.to_string_lossy()]);
        }
    });
}

pub(super) fn open_detached(program: &str, args: &[&str]) {
    let program = program.to_string();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
    let _ = std::thread::Builder::new().name("glide-terminal-open".into()).spawn(move || {
        let env = glide_sdk::system::launch_env();
        if let Ok(mut child) = std::process::Command::new(program).args(args).envs(env).spawn() {
            let _ = child.wait();
        }
    });
}
