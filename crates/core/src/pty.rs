//! Opening a PTY and starting the child on it.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::{env, mem, ptr};

use crate::{PaneConfig, PaneSize, clamp};

/// Open a PTY of `config.size` and start `config.program` on it. Returns the master side.
pub(crate) fn spawn(config: &PaneConfig) -> io::Result<(File, Child)> {
    let (mut master, mut slave) = (-1, -1);
    let mut size = winsize(config.size);
    // SAFETY: openpty only writes the two new fds; null name and termios mean defaults.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut size,
        )
    };
    if opened != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both fds are new and owned by nothing else.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    // SAFETY: fcntl and termios calls on fds we own, with a termios they fill in.
    unsafe {
        // Keep both ends out of other children; ours gets the slave as fds 0-2.
        libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(slave.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
        let mut termios: libc::termios = mem::zeroed();
        if libc::tcgetattr(master.as_raw_fd(), &mut termios) == 0 {
            termios.c_iflag |= libc::IUTF8; // backspace erases whole UTF-8 characters
            libc::tcsetattr(master.as_raw_fd(), libc::TCSANOW, &termios);
        }
    }

    let mut cmd = Command::new(&config.program);
    cmd.args(&config.args)
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave) // the parent's copies close when `cmd` drops, after the spawn
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .env("TERM_PROGRAM", "grammi")
        .env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    if env::var_os("LANG").is_none() {
        cmd.env("LANG", "en_US.UTF-8");
    }
    for (key, value) in &config.env {
        cmd.env(key, value);
    }
    if config.shell_integration && is_zsh(&config.program) {
        match crate::shims::install() {
            Ok(dir) => {
                // The caller's ZDOTDIR (or one passed in `env`) is where the user's files are.
                let user = config
                    .env
                    .iter()
                    .find(|(key, _)| key == "ZDOTDIR")
                    .map(|(_, value)| value.clone())
                    .or_else(|| env::var("ZDOTDIR").ok());
                if let Some(user) = user {
                    cmd.env("GRAMMI_USER_ZDOTDIR", user);
                }
                cmd.env("GRAMMI_HOOKS", dir.join("hooks.zsh"));
                cmd.env("ZDOTDIR", dir);
            }
            Err(err) => tracing::warn!("shell integration off: {err}"),
        }
    }
    let home = env::var_os("HOME").map(PathBuf::from);
    if let Some(dir) = config.cwd.clone().filter(|dir| dir.is_dir()).or(home) {
        cmd.current_dir(dir);
    }
    // SAFETY: runs between fork and exec, and only makes async-signal-safe calls.
    unsafe {
        cmd.pre_exec(|| {
            // A new session, with the PTY (already on fd 0) as its controlling terminal.
            if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY.into(), 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            // Ignored signals survive exec and std keeps the parent's mask: start clean.
            for signal in 1..32 {
                libc::signal(signal, libc::SIG_DFL); // all macOS signals; KILL and STOP just fail
            }
            let mut none: libc::sigset_t = mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, ptr::null_mut());
            Ok(())
        });
    }
    let child = cmd.spawn()?;
    Ok((File::from(master), child))
}

/// Tell the program its new size; the kernel sends it SIGWINCH.
pub(crate) fn resize(master: &File, size: PaneSize) {
    let size = winsize(size);
    // SAFETY: TIOCSWINSZ only reads the winsize behind the pointer.
    unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &size) };
}

fn is_zsh(program: &Path) -> bool {
    program.file_name().and_then(|name| name.to_str()) == Some("zsh")
}

fn winsize(size: PaneSize) -> libc::winsize {
    let size = clamp(size);
    libc::winsize {
        ws_row: size.rows,
        ws_col: size.cols,
        ws_xpixel: size.cols.saturating_mul(size.cell_width),
        ws_ypixel: size.rows.saturating_mul(size.cell_height),
    }
}
