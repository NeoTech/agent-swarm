//! Concurrent monitor sessions for issue #42. Each session uses the stream and cursor rules of docs/protocol.md, sections 5 and 8.

use std::fmt;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use coor::credentials;
use coor::error::{one_line, CoorError};
use coor::monitor::{self, MonitorOptions};
use coor::settings::Settings;
use coor::shown::Shown;

/// Run one independent session per channel. The CLI exits after the first
/// saved line with --once, or when no session remains.
pub fn run(settings: Vec<Settings>, options: &MonitorOptions) -> Result<ExitCode, CoorError> {
    let (done, results) = mpsc::channel();
    let printed = Arc::new(AtomicBool::new(false));
    for settings in settings {
        let done = done.clone();
        let options = options.clone();
        let printed = Arc::clone(&printed);
        let channel = settings.channel.clone();
        let session = std::thread::Builder::new().spawn(move || {
            let channel = settings.channel.as_str();
            let mut out = Output {
                once: options.limit == Some(1),
                printed,
                decisive: false,
                skipped: false,
            };
            let mut diag = Diagnostics(channel);
            let result =
                credentials::load_channel(&settings.home, &settings.channel, &settings.endpoint)
                    .and_then(|token| {
                        monitor::run(&settings, &token, &options, &mut out, &mut diag)
                    });
            // Other sessions cannot print another --once line. A
            // failed stdout or a failed cursor save after the line
            // must also end the process.
            if let Err(error) = &result {
                if !out.decisive && !out.skipped {
                    let _ = writeln!(diag, "coor monitor: {}", one_line(&error.to_string()));
                }
            }
            let _ = done.send((out.decisive, result));
        });
        if let Err(error) = session {
            let mut diag = Diagnostics(channel.as_str());
            let _ = writeln!(diag, "coor monitor: cannot start a monitor thread: {error}");
        }
    }
    drop(done);
    let mut exit = 1;
    for (decisive, result) in results {
        if decisive || result.is_ok() {
            return result.map(|()| ExitCode::SUCCESS);
        }
        if let Err(error) = result {
            exit = exit.max(error.exit_code());
        }
    }
    Ok(ExitCode::from(exit))
}

struct Output {
    once: bool,
    printed: Arc<AtomicBool>,
    decisive: bool,
    skipped: bool,
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_line(|out| out.write_all(buf))?;
        Ok(buf.len())
    }

    // Session::deliver uses writeln!, so the whole line is emitted under one lock.
    fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> io::Result<()> {
        self.write_line(|out| out.write_fmt(args))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Output {
    fn write_line(
        &mut self,
        write: impl FnOnce(&mut Shown<io::StdoutLock<'_>>) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut out = coor::shown::stdout();
        if self.once && self.printed.swap(true, Ordering::Relaxed) {
            self.skipped = true;
            return Err(io::Error::other(
                "another channel printed the requested line",
            ));
        }
        let result = write(&mut out).and_then(|()| out.flush());
        self.decisive = self.once || result.is_err();
        result
    }
}

struct Diagnostics<'a>(&'a str);

impl Write for Diagnostics<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        coor::shown::stderr().write(buf)
    }

    fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> io::Result<()> {
        write!(coor::shown::stderr(), "[{}] {args}", self.0)
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stderr().flush()
    }
}
