//! Real PTYs running small programs; every wait has a deadline, and no user shell config runs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use grammi_core::{Pane, PaneConfig, PaneEvent, PaneSize, ShellEvent, Snapshot};

fn spawn(program: &str, args: &[&str]) -> (Pane, Receiver<PaneEvent>) {
    let (tx, rx) = crossbeam_channel::unbounded();
    let config = PaneConfig {
        program: program.into(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        ..PaneConfig::default()
    };
    let pane = Pane::spawn(config, Arc::new(move |event| drop(tx.send(event)))).unwrap();
    (pane, rx)
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

/// Re-arm wake-ups the way the UI does until the screen passes `done`.
fn wait_for_screen(pane: &Pane, rx: &Receiver<PaneEvent>, done: impl Fn(&str) -> bool) {
    let deadline = deadline();
    let mut snapshot = Snapshot::default();
    loop {
        pane.update_snapshot(&mut snapshot);
        let screen = pane.with_terminal(|term| term.screen_text());
        if done(&screen) {
            return;
        }
        if let Err(err) = rx.recv_deadline(deadline) {
            panic!("{err}; screen:\n{screen}");
        }
    }
}

fn wait_for_exit(rx: &Receiver<PaneEvent>) -> Option<i32> {
    let deadline = deadline();
    loop {
        if let PaneEvent::Exited(code) = rx.recv_deadline(deadline).expect("no Exited event") {
            return code;
        }
    }
}

#[test]
fn reports_output_and_exit_code() {
    let (pane, rx) = spawn("/bin/sh", &["-c", "printf hello; exit 3"]);
    assert_eq!(wait_for_exit(&rx), Some(3));
    assert!(
        pane.with_terminal(|term| term.screen_text())
            .starts_with("hello\n")
    );
}

#[test]
fn input_reaches_the_program_and_drop_hangs_up() {
    let (pane, rx) = spawn("/bin/cat", &[]);
    pane.write(&b"ping\n"[..]);
    // Once from the terminal's echo, once from cat.
    wait_for_screen(&pane, &rx, |screen| screen.matches("ping").count() == 2);
    drop(pane);
    assert_eq!(wait_for_exit(&rx), None, "cat dies of SIGHUP");
}

#[test]
fn wakeups_wait_for_the_ui_to_copy() {
    // Three chunks of output, and no update_snapshot in between: one Wakeup.
    let (_pane, rx) = spawn(
        "/bin/sh",
        &["-c", "printf a; sleep 0.1; printf b; sleep 0.1; printf c"],
    );
    let deadline = deadline();
    let mut wakeups = 0;
    loop {
        match rx.recv_deadline(deadline).expect("no Exited event") {
            PaneEvent::Wakeup => wakeups += 1,
            PaneEvent::Exited(_) => break,
            _ => {}
        }
    }
    assert_eq!(wakeups, 1);
}

#[test]
fn zsh_integration_reports_the_prompt_and_the_folder() {
    let dir = std::env::temp_dir().join(format!("grammi-zsh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // /var is a symlink to /private/var; zsh reports the real path.
    let dir = std::fs::canonicalize(&dir).unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let config = PaneConfig {
        cwd: Some(dir.clone()),
        env: vec![("HOME".into(), dir.to_string_lossy().into_owned())],
        shell_integration: true,
        ..PaneConfig::default()
    };
    let _pane = Pane::spawn(config, Arc::new(move |event| drop(tx.send(event)))).unwrap();
    let deadline = deadline();
    let mut saw_prompt = false;
    let mut saw_dir = false;
    loop {
        if saw_prompt && saw_dir {
            break;
        }
        match rx.recv_deadline(deadline) {
            Ok(PaneEvent::Shell(ShellEvent::PromptStart)) => saw_prompt = true,
            Ok(PaneEvent::Shell(ShellEvent::Cwd { path, .. })) if path == dir => saw_dir = true,
            Ok(PaneEvent::Exited(code)) => panic!("zsh exited {code:?} before the prompt"),
            Ok(_) => {}
            Err(err) => panic!("{err}; prompt={saw_prompt} dir={saw_dir}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resize_reaches_the_pty() {
    let (pane, rx) = spawn("/bin/sh", &["-c", "read line; stty size"]);
    pane.resize(PaneSize {
        cols: 100,
        rows: 30,
        cell_width: 8,
        cell_height: 16,
    });
    pane.write(&b"\n"[..]);
    wait_for_screen(&pane, &rx, |screen| screen.contains("30 100"));
}
