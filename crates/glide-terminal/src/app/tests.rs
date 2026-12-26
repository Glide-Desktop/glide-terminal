use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use alacritty_terminal::event::Event as TermEvent;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point as GridPoint};
use alacritty_terminal::term::search::RegexSearch;
use iced::keyboard::key::{Code, Named, NativeCode, Physical};
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::pane_grid;

use super::commands::shortcut;
use super::selection::man_topic;
use super::*;
use crate::find;
use crate::i18n::Lang;
use crate::marks::{self, Mark};
use crate::session::{Bus, Feed};

#[test]
fn a_selected_word_that_looks_like_an_option_is_never_handed_to_man() {
    assert_eq!(man_topic(" printf "), Some("printf"));
    assert_eq!(man_topic("systemd.unit"), Some("systemd.unit"));
    assert_eq!(man_topic("-Pfoo"), None);
    assert_eq!(man_topic("-C.evil"), None);
    assert_eq!(man_topic("--help"), None);
    assert_eq!(man_topic("rm -rf"), None);
}

fn unidentified() -> Physical {
    Physical::Unidentified(NativeCode::Unidentified)
}

#[test]
fn plain_control_letters_always_reach_the_shell() {
    for letter in 'a'..='z' {
        let key = Key::Character(letter.to_string().into());
        assert_eq!(shortcut(&key, unidentified(), Modifiers::CTRL), None, "Ctrl+{letter}");
        assert_eq!(shortcut(&key, unidentified(), Modifiers::ALT), None, "Alt+{letter}");
    }
}

#[test]
fn super_combinations_belong_to_the_compositor() {
    let key = Key::Character("t".into());
    assert_eq!(shortcut(&key, unidentified(), Modifiers::LOGO | Modifiers::CTRL | Modifiers::SHIFT), None);
    assert_eq!(shortcut(&key, unidentified(), Modifiers::CTRL | Modifiers::SHIFT), Some(Command::NewTab));
}

#[test]
fn shortcuts_follow_the_physical_key_on_cyrillic_layouts() {
    let key = Key::Character("Е".into());
    let command = shortcut(&key, Physical::Code(Code::KeyT), Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(command, Some(Command::NewTab));
}

#[test]
fn arguments_accept_commands_directories_and_uris() {
    let launch = parse_args(["-e", "htop", "-d", "5"].map(String::from));
    assert_eq!(launch.command, Some(("htop".into(), vec!["-d".into(), "5".into()])));
    let launch = parse_args(["-e", "ls -la"].map(String::from));
    assert_eq!(launch.command, Some(("sh".into(), vec!["-c".into(), "ls -la".into()])));
    let launch = parse_args(["--working-directory=/tmp"].map(String::from));
    assert_eq!(launch.directory, Some(PathBuf::from("/tmp")));
    let launch = parse_args(["file:///home/me/My%20Files"].map(String::from));
    assert_eq!(launch.directory, Some(PathBuf::from("/home/me/My Files")));
}

#[test]
fn a_lone_argument_naming_an_existing_file_runs_that_file_instead_of_a_shell_line() {
    let folder = std::env::temp_dir().join(format!("glide-terminal args {}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    let program = folder.join("run me.sh");
    std::fs::write(&program, "#!/bin/sh\n").expect("a scratch program");
    let path = program.to_string_lossy().into_owned();
    let launches: Vec<Launch> =
        ["-e", "-x", "--command"].map(|flag| parse_args([flag.to_string(), path.clone()])).into();
    let _ = std::fs::remove_dir_all(&folder);
    for launch in launches {
        assert_eq!(launch.command, Some((path.clone(), Vec::new())));
    }
}

#[test]
fn double_dash_is_exact_argv_and_never_goes_through_a_shell() {
    let hostile = "echo hi; $(touch pwned) `id`";
    let launch = parse_args(["--", hostile].map(String::from));
    assert_eq!(launch.command, Some((hostile.into(), Vec::new())));
    let launch = parse_args(["--", "ls", "-la", "a b"].map(String::from));
    assert_eq!(launch.command, Some(("ls".into(), vec!["-la".into(), "a b".into()])));
    let launch = parse_args(["-e", hostile].map(String::from));
    assert_eq!(launch.command, Some(("sh".into(), vec!["-c".into(), hostile.into()])));
}

#[test]
fn find_queries_are_literal() {
    assert_eq!(escape("a.b*(c)"), "a\\.b\\*\\(c\\)");
    assert!(RegexSearch::new(&format!("(?i){}", escape("[x]+?"))).is_ok());
}

fn press(key: Key, text: Option<&str>) -> Message {
    press_with(key, text, Modifiers::empty())
}

fn press_with(key: Key, text: Option<&str>, modifiers: Modifiers) -> Message {
    Message::Key(
        keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: unidentified(),
            location: keyboard::Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        },
        false,
    )
}

#[test]
fn typed_keys_reach_the_program_and_return_marks_the_prompt_line() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let (mut app, _) = App::with_launch(Launch { command: Some(("cat".into(), Vec::new())), directory: None });
    app.prefs = Preferences::default();
    let _ = app.update(Message::Feed(Feed::Connected(Bus(sender))));
    for (key, text) in [("h", Some("h")), ("i", None)] {
        let _ = app.update(press(Key::Character(key.into()), text));
    }
    let _ = app.update(press(Key::Named(Named::Enter), None));
    let deadline = Instant::now() + Duration::from_secs(10);
    let screen = |app: &App| {
        let term = app.focused().expect("a pane").term.lock();
        term.bounds_to_string(GridPoint::new(Line(0), Column(0)), GridPoint::new(Line(1), term.last_column()))
    };
    let pump = |app: &mut App| {
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        let _ = app.update(Message::Feed(Feed::Events(events)));
    };
    while !screen(&app).starts_with("hi\nhi") && Instant::now() < deadline {
        pump(&mut app);
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(50));
    pump(&mut app);
    assert!(screen(&app).starts_with("hi\nhi"), "{:?}", screen(&app));
    let term = app.focused().expect("a pane").term.lock();
    assert_eq!(marks::at(&term, Line(0)), Some(Mark::Line));
    assert_eq!(marks::at(&term, Line(1)), None);
}

#[test]
fn hint_mode_narrows_by_typed_labels_resets_on_a_miss_and_ends_on_a_pick() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let script = "printf 'https://a.example ~/one\\n'; exec cat";
    let launch = Launch { command: Some(("sh".into(), vec!["-c".into(), script.into()])), directory: None };
    let (mut app, _) = App::with_launch(launch);
    let _ = app.update(Message::Feed(Feed::Connected(Bus(sender))));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        let _ = app.update(Message::Feed(Feed::Events(events)));
        let _ = app.update(Message::Command(Command::Hints));
        if app.hint_mode.as_ref().is_some_and(|mode| mode.items.len() == 2) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let labels = |app: &App| app.hint_mode.as_ref().map(|mode| mode.typed.clone());
    assert_eq!(app.hint_mode.as_ref().map(|mode| mode.items.len()), Some(2));
    let _ = app.update(press(Key::Character("x".into()), Some("x")));
    assert_eq!(labels(&app), Some(String::new()), "a letter no label starts with clears the input");
    let _ = app.update(press(Key::Named(Named::Escape), None));
    assert!(app.hint_mode.is_none());
    let _ = app.update(Message::Command(Command::Hints));
    let _ = app.update(press_with(Key::Character("S".into()), Some("S"), Modifiers::SHIFT));
    assert!(app.hint_mode.is_none(), "a full label picks its hint, Shift copies instead of opening");
}

#[test]
fn a_tab_the_strip_reorders_moves_with_its_panes_and_stays_selected() {
    let (sender, _receiver) = std::sync::mpsc::channel();
    let (mut app, _) = App::with_launch(Launch { command: Some(("cat".into(), Vec::new())), directory: None });
    let _ = app.update(Message::Feed(Feed::Connected(Bus(sender))));
    let _ = app.update(Message::Command(Command::NewTab));
    let _ = app.update(Message::Command(Command::NewTab));
    let ids = |app: &App| app.tabs.iter().map(|tab| tab.focused().expect("a pane").id).collect::<Vec<_>>();
    let before = ids(&app);
    let _ = app.update(Message::TabPressed(0));
    let _ = app.update(Message::TabMoved(0, 1));
    let _ = app.update(Message::TabMoved(1, 2));
    assert_eq!(ids(&app), vec![before[1], before[2], before[0]]);
    assert_eq!(app.active, 2);
    let _ = app.update(Message::TabMoved(2, 9));
    assert_eq!(ids(&app), vec![before[1], before[2], before[0]], "a slot past the end is the last one");
    let _ = app.update(Message::Command(Command::MoveTab(-1)));
    assert_eq!(ids(&app), vec![before[1], before[0], before[2]]);
    assert_eq!(app.active, 1);
}

fn review_app() -> App {
    let (sender, _receiver) = std::sync::mpsc::channel();
    let (mut app, _) = App::with_launch(Launch { command: Some(("cat".into(), Vec::new())), directory: None });
    app.prefs = Preferences { shell: Some("cat".into()), ..Preferences::default() };
    let _ = app.update(Message::Feed(Feed::Connected(Bus(sender))));
    app
}

#[test]
fn confirmation_follows_its_tab_when_an_earlier_tab_exits() {
    let mut app = review_app();
    let _ = app.update(Message::Command(Command::NewTab));
    let _ = app.update(Message::Command(Command::NewTab));
    let ids: Vec<_> = app.tabs.iter().map(|tab| tab.id).collect();
    let _ = app.request_close(Scope::Tab(ids[1]));
    assert!(app.confirm.is_some());
    let _ = app.close(Scope::Tab(ids[0]));
    let _ = app.update(Message::Confirm(true));
    assert_eq!(app.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>(), [ids[2]]);
}

#[test]
fn explicitly_launched_programs_ask_before_closing_and_enter_defaults_to_cancel() {
    let mut app = review_app();
    let _ = app.update(Message::CloseRequested);
    assert!(app.confirm.is_some());
    let _ = app.update(press(Key::Named(Named::Enter), None));
    assert!(app.confirm.is_none());
    assert_eq!(app.tabs.len(), 1);
}

#[test]
fn reopening_find_rejects_an_old_sessions_outcome() {
    let mut app = review_app();
    let _ = app.update(Message::Command(Command::Find));
    let _ = app.update(Message::FindInput("foo".into()));
    let previous = app.find.as_ref().unwrap().generation;
    let _ = app.update(Message::FindClose);
    let _ = app.update(Message::Command(Command::Find));
    let _ = app.update(Message::FindInput("bar".into()));
    assert_ne!(app.find.as_ref().unwrap().generation, previous);
    let revision = app.focused().unwrap().revision.load(Ordering::Acquire);
    let _ = app.update(Message::Found(Some(find::Outcome {
        generation: previous,
        found: None,
        total: 999,
        index: 999,
        revision,
    })));
    assert_eq!(app.find.as_ref().unwrap().total, 0);
}

#[test]
fn switching_panes_cancels_find_and_transfers_terminal_focus() {
    let mut app = review_app();
    let first = app.focused().unwrap().id;
    let _ = app.update(Message::Command(Command::SplitRight));
    let second = app.focused().unwrap().id;
    assert_ne!(first, second);
    assert!(!app.pane_mut(first).unwrap().term.lock().is_focused);
    assert!(app.focused().unwrap().term.lock().is_focused);
    let _ = app.update(Message::Command(Command::Find));
    let _ = app.update(Message::Command(Command::FocusPane(pane_grid::Direction::Left)));
    assert!(app.find.is_none());
    assert!(app.focused().unwrap().term.lock().is_focused);
    assert!(!app.pane_mut(second).unwrap().term.lock().is_focused);
}

#[test]
fn f3_without_find_reaches_the_program_and_tab_changes_end_hints() {
    let mut app = review_app();
    let _ = app.update(press(Key::Named(Named::F3), None));
    assert!(app.find.is_none());
    app.hint_mode = Some(HintMode { pane: app.focused().unwrap().id, items: Vec::new(), typed: String::new() });
    let _ = app.update(Message::Command(Command::NewTab));
    assert!(app.hint_mode.is_none());
}

#[test]
fn focusing_a_tab_from_the_launcher_search_clears_its_marks_and_ends_find_like_a_click() {
    let mut app = review_app();
    let _ = app.update(Message::Command(Command::NewTab));
    let first = app.tabs[0].id.0;
    app.tabs[0].bell = true;
    app.tabs[0].activity = true;
    app.find = Some(Find::default());
    assert_eq!(app.active, 1);
    let _ = app.update(Message::Remote(crate::service::Request::FocusTab(first)));
    assert_eq!(app.active, 0);
    assert!(!app.tabs[0].bell && !app.tabs[0].activity, "the marks mean unseen output");
    assert!(app.find.is_none(), "a find bar belongs to the tab it was opened in");
}

#[test]
fn local_file_uris_preserve_bytes_and_reject_remote_hosts_and_nuls() {
    use std::os::unix::ffi::OsStrExt;
    assert_eq!(local_uri_path("file:///tmp/a%ff").unwrap().as_os_str().as_bytes(), b"/tmp/a\xff");
    assert_eq!(local_uri_path("file://localhost/tmp/a"), Some(PathBuf::from("/tmp/a")));
    assert!(local_uri_path("file://remote/tmp/a").is_none());
    assert!(local_uri_path("file:///tmp/a%00").is_none());
}

#[test]
fn a_new_look_from_the_host_rethemes_the_app_without_touching_its_preferences() {
    let mut app = review_app();
    let prefs = app.prefs.clone();
    let look = ShellLook::parse("[general]\nlanguage = \"en\"\n[topbar]\nappearance = \"light\"\n", false);
    app.follow_look(&look, look.paint());
    assert_eq!(app.paint.tokens.appearance, glide_sdk::theme::Appearance::Light);
    assert_eq!(app.lang, Lang::En);
    assert_eq!(app.prefs, prefs);
}

#[test]
fn menu_arrows_select_actions_and_escape_starts_a_reversible_close() {
    let mut app = review_app();
    let _ = app.update(Message::Command(Command::Options));
    let _ = app.update(press(Key::Named(Named::ArrowDown), None));
    assert_eq!(app.menu.as_ref().unwrap().selected, Some(1));
    let _ = app.update(press(Key::Named(Named::End), None));
    assert_eq!(
        app.menu.as_ref().unwrap().selected,
        Some(crate::chrome::menu_actions(&app, &MenuKind::Options).len() - 1)
    );
    let _ = app.update(press(Key::Named(Named::Escape), None));
    assert!(!app.menu_open());
    let _ = app.update(Message::Command(Command::Options));
    assert!(app.menu_open());
}

#[test]
fn a_hidden_tab_marks_its_output_once_and_is_heard_again_when_shown() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let (mut app, _) = App::with_launch(Launch { command: Some(("cat".into(), Vec::new())), directory: None });
    app.prefs = Preferences { shell: Some("cat".into()), ..Preferences::default() };
    let _ = app.update(Message::Feed(Feed::Connected(Bus(sender))));
    let hidden = app.focused().unwrap().id;
    let _ = app.update(Message::Command(Command::NewTab));
    let wakes = |app: &mut App| {
        app.pane(hidden).unwrap().write(&b"x\n"[..]);
        let until = Instant::now() + Duration::from_millis(400);
        let mut wakes = 0;
        while let Ok((id, signal)) = receiver.recv_timeout(until.saturating_duration_since(Instant::now())) {
            wakes += usize::from(matches!(signal, crate::session::Signal::Term(TermEvent::Wakeup)));
            let _ = app.update(Message::Feed(Feed::Events(vec![(id, signal)])));
        }
        wakes
    };
    assert!(wakes(&mut app) <= 1);
    assert!(app.tabs[0].activity);
    assert_eq!(wakes(&mut app), 0, "the mark is already there");
    let _ = app.update(Message::TabPressed(0));
    assert!(wakes(&mut app) > 0);
}

#[test]
fn a_tick_leaves_the_selection_alone_and_counts_again_after_output() {
    let mut app = review_app();
    let _ = app.update(Message::Command(Command::Find));
    let pane = app.focused().unwrap();
    let (term, revision) = (std::sync::Arc::clone(&pane.term), std::sync::Arc::clone(&pane.revision));
    let mut processor: alacritty_terminal::vte::ansi::Processor = alacritty_terminal::vte::ansi::Processor::new();
    processor.advance(&mut *term.lock(), b"foo\r\nbar\r\n");
    revision.fetch_add(1, Ordering::Release);
    term.lock().selection = Some(alacritty_terminal::selection::Selection::new(
        alacritty_terminal::selection::SelectionType::Lines,
        GridPoint::new(Line(1), Column(0)),
        alacritty_terminal::index::Side::Left,
    ));
    let _ = app.update(Message::Tick);
    assert!(term.lock().selection.is_some(), "an empty query has nothing to look for");
    let _ = app.update(Message::FindInput("foo".into()));
    assert!(app.find.as_ref().unwrap().counting);
    let before = revision.fetch_add(1, Ordering::Release);
    assert!(app.find_outdated());
    let _ = app.update(Message::Tick);
    let find = app.find.as_ref().unwrap();
    assert!(find.counting && find.current.is_some());
    assert_eq!(find.revision, before + 1);
    assert!(!app.find_outdated());
}

#[test]
fn the_cursor_stops_blinking_in_its_visible_phase_after_a_while_without_input() {
    let mut app = review_app();
    app.window.focused = true;
    app.typed = Instant::now().checked_sub(super::appearance::BLINK * 21).unwrap();
    assert!(app.blink_visible());
    app.typed = Instant::now().checked_sub(super::appearance::BLINK).unwrap();
    assert!(!app.blink_visible());
}
