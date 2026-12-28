use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use anyhow::{bail, Result};
use crossterm::event::{self, Event};

/// Terminal events, read on a thread of their own: when the terminal goes
/// away, crossterm's read never returns, and the event loop must still notice
/// [`end_requested`].
pub struct Events(Receiver<std::io::Result<Event>>);

impl Events {
    pub fn listen() -> Result<Self> {
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("terminal-events".into())
            .spawn(move || loop {
                let event = event::read();
                let failed = event.is_err();
                if sender.send(event).is_err() || failed {
                    return;
                }
            })?;
        Ok(Events(receiver))
    }

    /// The next event, if there is one within `timeout`.
    pub fn next(&self, timeout: Duration) -> Result<Option<Event>> {
        match self.0.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event?)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => bail!("reading from the terminal failed"),
        }
    }
}

static END_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Whether the terminal was closed or the process was told to terminate.
pub fn end_requested() -> bool {
    END_REQUESTED.load(Ordering::SeqCst)
}

/// Turn SIGHUP and SIGTERM into [`end_requested`], so that the event loop can
/// end in an orderly way instead of the process being killed.
#[cfg(unix)]
pub fn watch_for_end() {
    extern "C" fn request_end(_: libc::c_int) {
        END_REQUESTED.store(true, Ordering::SeqCst);
    }
    let handler = request_end as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in [libc::SIGHUP, libc::SIGTERM] {
        // SAFETY: the handler only stores to an atomic, which is allowed in a
        // signal handler.
        unsafe {
            // `nohup` ignores SIGHUP; leave it that way.
            if libc::signal(signal, handler) == libc::SIG_IGN {
                libc::signal(signal, libc::SIG_IGN);
            }
        }
    }
}

#[cfg(not(unix))]
pub fn watch_for_end() {}
