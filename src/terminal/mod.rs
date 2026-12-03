//! Terminal session management backed by a real PTY.
//!
//! The reader thread never blocks the UI: it pumps bytes into a bounded queue
//! and the UI drains them on the next frame via [`TerminalSession::poll`].

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use uuid::Uuid;

pub struct TerminalOptions {
    pub shell: String,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            shell: crate::native::login_shell(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
            env: Vec::new(),
            cols: 100,
            rows: 28,
        }
    }
}

struct Shared {
    queue: VecDeque<u8>,
    exit_code: i32,
    alive: bool,
    closed: bool,
}

pub struct TerminalSession {
    pub id: Uuid,
    pub title: String,
    pub cwd: PathBuf,
    parser: vt100::Parser,
    writer: Box<dyn Write + Send>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    pid: Option<u32>,
    shared: Arc<Mutex<Shared>>,
    changed: bool,
    killed: Arc<AtomicBool>,
}

impl TerminalSession {
    pub fn spawn(options: TerminalOptions) -> Result<Self, String> {
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: options.rows,
                cols: options.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Could not allocate a pseudo-terminal: {e}"))?;

        let mut cmd = CommandBuilder::new(&options.shell);
        // Interactive login-ish shell without stealing the user's dotfiles twice.
        cmd.arg("-l");
        cmd.cwd(&options.cwd);
        cmd.env("PWD", &options.cwd);
        cmd.env_remove("OLDPWD");
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("PALM", "1");
        cmd.env("TERM_PROGRAM", "Palm");
        for (k, v) in &options.env {
            cmd.env(k, v);
        }

        let pid = pair.master.process_group_leader().map(|p| p as u32);
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Could not start {}: {e}", options.shell))?;
        drop(pair.slave);

        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Could not open terminal input: {e}"))?;
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Could not open terminal output: {e}"))?;

        let shared = Arc::new(Mutex::new(Shared {
            queue: VecDeque::with_capacity(8192),
            exit_code: -1,
            alive: true,
            closed: false,
        }));
        let killed = Arc::new(AtomicBool::new(false));

        {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("palm-pty-reader".into())
                .spawn(move || {
                    let mut buf = [0u8; 8192];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                if let Ok(mut s) = shared.lock() {
                                    s.queue.extend(&buf[..n]);
                                    // Bound memory for runaway programs; the UI drains quickly.
                                    while s.queue.len() > 4 * 1024 * 1024 {
                                        s.queue.pop_front();
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    if let Ok(mut s) = shared.lock() {
                        s.closed = true;
                    }
                })
                .ok();
        }
        {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("palm-pty-wait".into())
                .spawn(move || {
                    let code = child.wait().map(|s| s.exit_code() as i32).unwrap_or(-1);
                    if let Ok(mut s) = shared.lock() {
                        s.exit_code = code;
                        s.alive = false;
                    }
                })
                .ok();
        }

        let shell_name = PathBuf::from(&options.shell)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "shell".into());

        Ok(Self {
            id: Uuid::new_v4(),
            title: shell_name,
            cwd: options.cwd,
            parser: vt100::Parser::new(options.rows, options.cols, 2000),
            writer,
            master: pair.master,
            pid,
            shared,
            changed: true,
            killed,
        })
    }

    /// Process pending output. Returns true if the rendered screen changed.
    pub fn poll(&mut self) -> bool {
        let bytes = {
            let mut shared = match self.shared.lock() {
                Ok(s) => s,
                Err(_) => return false,
            };
            if shared.queue.is_empty() {
                Vec::new()
            } else {
                shared.queue.drain(..).collect::<Vec<u8>>()
            }
        };
        if !bytes.is_empty() {
            self.parser.process(&bytes);
            self.changed = true;
        }
        std::mem::take(&mut self.changed)
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    pub fn paste(&mut self, text: &str) {
        let bracketed = self.parser.screen().bracketed_paste();
        if bracketed {
            self.write(b"\x1b[200~");
            self.write(text.as_bytes());
            self.write(b"\x1b[201~");
        } else {
            self.write(text.as_bytes());
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        self.parser.set_size(rows, cols);
        self.changed = true;
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    pub fn parser_mut(&mut self) -> &mut vt100::Parser {
        &mut self.parser
    }

    pub fn is_alive(&self) -> bool {
        self.shared.lock().map(|s| s.alive).unwrap_or(false)
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.shared.lock().ok().and_then(|s| {
            if s.alive {
                None
            } else {
                Some(s.exit_code)
            }
        })
    }

    pub fn kill(&mut self) {
        if self.killed.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(pid) = self.pid {
            unsafe {
                let _ = libc::kill(-(pid as i32), libc::SIGTERM);
                let _ = libc::kill(pid as i32, libc::SIGTERM);
            }
        }
    }

    pub fn clear(&mut self) {
        self.parser.process(b"\x1b[2J\x1b[H");
        self.changed = true;
    }

    pub fn title(&self) -> String {
        self.title.clone()
    }

    pub fn scroll(&mut self, delta: i32) {
        let offset = self.parser.screen().scrollback() as i32;
        let new = (offset + delta).max(0) as usize;
        self.parser.set_scrollback(new);
        self.changed = true;
    }

    pub fn reset_scroll(&mut self) {
        self.parser.set_scrollback(0);
        self.changed = true;
    }

    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    pub fn shell_label(&self) -> String {
        format!("{} — {}", self.title, self.cwd.display())
    }

    /// Plain text of the visible screen, trimmed to the last `max_lines`.
    pub fn transcript(&self, max_lines: usize) -> String {
        let contents = self.parser.screen().contents();
        let lines: Vec<&str> = contents.lines().collect();
        let start = lines.len().saturating_sub(max_lines);
        let mut out = lines[start..].join("\n");
        while out.ends_with('\n') || out.ends_with(' ') {
            out.pop();
        }
        out
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        if !self.killed.swap(true, Ordering::SeqCst) {
            if let Some(pid) = self.pid {
                unsafe {
                    let _ = libc::kill(-(pid as i32), libc::SIGTERM);
                    let _ = libc::kill(pid as i32, libc::SIGTERM);
                }
            }
        }
    }
}

/// Hint the UI with the default shell title.
pub fn default_shell() -> String {
    crate::native::login_shell()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_and_read_echo() {
        let mut opts = TerminalOptions::default();
        opts.shell = "/bin/zsh".into();
        opts.cwd = std::env::temp_dir();
        opts.cols = 80;
        opts.rows = 24;
        let mut term = TerminalSession::spawn(opts).unwrap();
        term.write(b"printf 'palm-ok\\n'\n");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        let mut contents = String::new();
        while std::time::Instant::now() < deadline {
            term.poll();
            contents = term.screen().contents();
            if contents.contains("palm-ok") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(contents.contains("palm-ok"), "screen: {contents:?}");
        term.kill();
    }
}
