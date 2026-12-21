//! Runs the interface from the launch to a clean stop.
use crate::cli::Options;
use crate::texts::{Texts, texts};
use std::io::{self, IsTerminal as _, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tss_ipc::Command;
use tss_web::{Backend, LaunchFile, Launcher, LocalServer};

/// How often to look if the launch file is still needed.
const FILE_CHECK: Duration = Duration::from_millis(250);
/// Time given to the program to close its data. A crash later loses nothing
/// that was confirmed, so waiting forever would not help.
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);

/// Serves the interface until the user or the system stops the program.
///
/// `directory` is the directory of the profile. It is private to the user, and
/// the caller holds its lock. Install nothing on signals before this call.
pub async fn run<B: Backend>(
    backend: Arc<B>,
    directory: &Path,
    options: &Options,
) -> io::Result<()> {
    let stop = stop_requested()?;
    let console = Console {
        open_browser: options.open_browser,
        texts: texts(),
        output: io::stdout(),
        open: |path: &Path| open::that_detached(path),
    };
    run_with(backend, directory, console, enter_key(), stop).await
}

/// How the program speaks to the user before the interface is open.
struct Console<W, O> {
    open_browser: bool,
    texts: &'static Texts,
    output: W,
    open: O,
}

async fn run_with<B: Backend>(
    backend: Arc<B>,
    directory: &Path,
    mut console: Console<impl Write, impl Fn(&Path) -> io::Result<()>>,
    mut reopen: mpsc::Receiver<()>,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    LaunchFile::delete_old(directory)?;
    let server = LocalServer::bind(0).await?;
    let launcher = server.launcher();
    let (stop_server, stopped) = oneshot::channel::<()>();
    let mut serving = tokio::spawn(server.serve(Arc::clone(&backend), async move {
        // The sender disappears if this function returns early: stop too.
        let _ = stopped.await;
    }));

    let mut stop = std::pin::pin!(stop);
    let mut file = console.show(&launcher, directory)?;
    console.say(console.texts.stop);
    if !reopen.is_closed() {
        console.say(console.texts.reopen);
    }
    let mut can_reopen = true;
    let early_end = loop {
        tokio::select! {
            () = &mut stop => break None,
            result = &mut serving => break Some(result),
            key = reopen.recv(), if can_reopen => match key {
                Some(()) => {
                    // The old file goes first: the new one has the same name.
                    drop(file.take());
                    file = console.show(&launcher, directory)?;
                }
                None => can_reopen = false,
            },
            () = tokio::time::sleep(FILE_CHECK), if file.is_some() => {
                if !launcher.is_waiting() {
                    file = None;
                }
            }
        }
    };
    drop(file);
    console.say(console.texts.stopping);
    let served = match early_end {
        Some(result) => result,
        None => {
            let _ = stop_server.send(());
            serving.await
        }
    };
    // The page is gone. Now the keys leave the memory.
    let locked = tokio::time::timeout(LOCK_TIMEOUT, backend.dispatch(Command::Lock)).await;
    if !matches!(locked, Ok(Ok(_))) {
        return Err(io::Error::other("the vault did not lock in time"));
    }
    served.map_err(|_| io::Error::other("the local server failed"))?
}

impl<W: Write, O: Fn(&Path) -> io::Result<()>> Console<W, O> {
    /// A closed terminal must not stop the program.
    fn say(&mut self, text: &str) {
        let _ = writeln!(self.output, "{text}");
        let _ = self.output.flush();
    }

    /// Opens the browser, or shows the address. The address never goes in the
    /// arguments of the browser: they are visible to the other users.
    fn show(&mut self, launcher: &Launcher, directory: &Path) -> io::Result<Option<LaunchFile>> {
        if !self.open_browser {
            let url = launcher
                .one_time_url()
                .map_err(|_| io::Error::other("no random source"))?;
            self.say(self.texts.address);
            self.say(&url);
            return Ok(None);
        }
        let file = LaunchFile::create(launcher, directory)?;
        if (self.open)(file.path()).is_ok() {
            self.say(self.texts.opening);
        } else {
            self.say(self.texts.cannot_open);
        }
        Ok(Some(file))
    }
}

/// Ends when the user or the system asks the program to stop. The handlers are
/// ready when this function returns.
fn stop_requested() -> io::Result<impl Future<Output = ()>> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        let mut hang_up = signal(SignalKind::hangup())?;
        Ok(async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
                _ = hang_up.recv() => {}
            }
        })
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
        let (mut interrupt, mut pause) = (ctrl_c()?, ctrl_break()?);
        let (mut close, mut logoff, mut shutdown) =
            (ctrl_close()?, ctrl_logoff()?, ctrl_shutdown()?);
        Ok(async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = pause.recv() => {}
                _ = close.recv() => {}
                _ = logoff.recv() => {}
                _ = shutdown.recv() => {}
            }
        })
    }
}

/// One message each time the user presses Enter. The channel is closed if there
/// is no terminal.
fn enter_key() -> mpsc::Receiver<()> {
    let (sender, receiver) = mpsc::channel(1);
    if io::stdin().is_terminal() && is_in_foreground() {
        // A thread of its own: a read of the terminal cannot be cancelled, and
        // the program must stop without waiting for it.
        std::thread::spawn(move || {
            for line in io::stdin().lines() {
                if line.is_err() || sender.blocking_send(()).is_err() {
                    return;
                }
            }
        });
    }
    receiver
}

/// A program started with `&` is suspended by the system if it reads the
/// terminal.
#[cfg(unix)]
fn is_in_foreground() -> bool {
    rustix::termios::tcgetpgrp(io::stdin()).is_ok_and(|group| group == rustix::process::getpgrp())
}

#[cfg(not(unix))]
fn is_in_foreground() -> bool {
    true
}

#[cfg(test)]
mod tests;
