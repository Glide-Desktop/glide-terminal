use std::path::{Path, PathBuf};

use crate::session::Launch;

#[must_use]
pub fn uri_path(arg: &str) -> PathBuf {
    local_uri_path(arg).unwrap_or_else(|| PathBuf::from(arg))
}

#[must_use]
pub(crate) fn local_uri_path(arg: &str) -> Option<PathBuf> {
    if arg.starts_with("file://") {
        glide_config::uri::local_path(arg)
    } else if has_scheme(arg) {
        None
    } else {
        Some(PathBuf::from(arg))
    }
}

fn has_scheme(arg: &str) -> bool {
    arg.split_once(':').is_some_and(|(scheme, _)| {
        let mut chars = scheme.chars();
        chars.next().is_some_and(|first| first.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

#[must_use]
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Launch {
    let mut launch = Launch::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(directory) = arg.strip_prefix("--working-directory=") {
            launch.directory = Some(uri_path(directory));
        } else if matches!(arg.as_str(), "--working-directory" | "-d" | "--cwd") {
            launch.directory = args.next().map(|directory| uri_path(&directory));
        } else if matches!(arg.as_str(), "-e" | "-x" | "--command" | "--") {
            let exact = arg == "--";
            let mut rest: Vec<String> = args.by_ref().collect();
            if !exact && rest.len() == 1 && rest[0].contains(char::is_whitespace) && !Path::new(&rest[0]).exists() {
                rest = vec!["sh".into(), "-c".into(), rest.remove(0)];
            }
            if !rest.is_empty() {
                let program = rest.remove(0);
                launch.command = Some((program, rest));
            }
        } else if !arg.starts_with('-') {
            launch.directory = Some(uri_path(&arg));
        }
    }
    launch
}
