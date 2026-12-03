//! The terminal: one thread reads it, and the input goes to the foreground app only.

use std::io::{Read, Write};
use std::mem::MaybeUninit;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::Notify;
use wasmtime::{format_err, Result};
use wasmtime_wasi::cli::{IsTerminal, StdinStream};

/// Ctrl-C. The kernel's ISIG is off, so it arrives as a character (see `Console::start`).
pub const INTERRUPT: u8 = 0x03;

/// What the terminal produced.
#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    Data(Vec<u8>),
    Interrupt,
}

/// Splits what one `read` returned at each Ctrl-C. The unfinished line typed before a Ctrl-C is
/// dropped, as a tty does on SIGINT; complete lines before it are kept.
pub fn split_input(chunk: &[u8]) -> Vec<Input> {
    let segments: Vec<&[u8]> = chunk.split(|&b| b == INTERRUPT).collect();
    let last = segments.len() - 1;
    segments
        .into_iter()
        .enumerate()
        .flat_map(|(i, segment)| {
            let data = if i < last {
                complete_lines(segment)
            } else {
                segment
            };
            let data = (!data.is_empty()).then(|| Input::Data(data.to_vec()));
            let interrupt = (i < last).then_some(Input::Interrupt);
            data.into_iter().chain(interrupt)
        })
        .collect()
}

/// `segment` up to and including its last newline.
fn complete_lines(segment: &[u8]) -> &[u8] {
    segment
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(&segment[..0], |last| &segment[..=last])
}

/// What to do with one input.
#[derive(Debug, PartialEq, Eq)]
pub enum Route<'a, T> {
    Send(&'a T, &'a [u8]),
    Interrupt(&'a T),
    Ignore,
}

/// Identifies one app in a `Foreground`, so that it can remove itself and nobody else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppId(u64);

#[derive(Debug)]
struct Entry<T> {
    id: AppId,
    app: T,
    /// Ctrl-C was delivered to it; it is only waiting to end, so it gets no more input.
    interrupted: bool,
}

/// The apps that read the terminal. The last one that has not been interrupted is the foreground.
/// The first (the shell) cannot be interrupted: there is nothing to go back to. After the terminal
/// ended (`closed`) no app is kept: each one sees an end of input.
#[derive(Debug)]
pub struct Foreground<T> {
    entries: Vec<Entry<T>>,
    next_id: u64,
    open: bool,
}

impl<T> Foreground<T> {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 0,
            open: true,
        }
    }

    /// Puts `app` in front. The returned id removes it again.
    pub fn pushed(self, app: T) -> (Self, AppId) {
        let id = AppId(self.next_id);
        let entry = Entry {
            id,
            app,
            interrupted: false,
        };
        let entries = if self.open {
            self.entries.into_iter().chain([entry]).collect()
        } else {
            self.entries
        };
        let next_id = self.next_id + 1;
        (
            Self {
                entries,
                next_id,
                ..self
            },
            id,
        )
    }

    /// Without the app `id` (no change if it is not there, e.g. after `closed`).
    pub fn removed(self, id: AppId) -> Self {
        let entries = self.entries.into_iter().filter(|e| e.id != id).collect();
        Self { entries, ..self }
    }

    /// With the foreground app marked as interrupted, so later input goes to the app below it.
    /// Does nothing when only the shell is left.
    pub fn interrupted(self) -> Self {
        let target = self.interruptible();
        let entries = self
            .entries
            .into_iter()
            .enumerate()
            .map(|(i, entry)| Entry {
                interrupted: entry.interrupted || Some(i) == target,
                ..entry
            })
            .collect();
        Self { entries, ..self }
    }

    /// The terminal ended: drops every app (each sees an end of input) and keeps no later one.
    pub fn closed(self) -> Self {
        Self {
            entries: Vec::new(),
            open: false,
            ..self
        }
    }

    pub fn depth(&self) -> usize {
        self.entries.len()
    }

    pub fn route<'a>(&'a self, input: &'a Input) -> Route<'a, T> {
        match (self.front(), input) {
            (Some(entry), Input::Data(bytes)) => Route::Send(&entry.app, bytes),
            (Some(_), Input::Interrupt) => self
                .interruptible()
                .map_or(Route::Ignore, |i| Route::Interrupt(&self.entries[i].app)),
            (None, _) => Route::Ignore,
        }
    }

    /// The last app that has not been interrupted.
    fn front(&self) -> Option<&Entry<T>> {
        self.entries.iter().rev().find(|e| !e.interrupted)
    }

    /// Index of the app Ctrl-C would stop: the front one, unless it is the shell.
    fn interruptible(&self) -> Option<usize> {
        self.entries
            .iter()
            .rposition(|e| !e.interrupted)
            .filter(|&i| i > 0)
    }
}

impl<T> Default for Foreground<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// The terminal side of one running app.
struct Sink {
    data: UnboundedSender<Vec<u8>>,
    interrupt: Arc<Notify>,
}

/// The terminal. Created once, by the runtime that hosts a shell.
pub(crate) struct Console {
    // Replaced as a whole on every change (`Foreground` is a value); the lock only orders the
    // replacements between the reader task and the apps that start and end.
    foreground: Mutex<Foreground<Sink>>,
}

impl Console {
    /// A console that nothing reads yet.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            foreground: Mutex::new(Foreground::new()),
        })
    }

    /// Turns the kernel's Ctrl-C handling off, starts the reader thread and the task that routes
    /// its input. Needs a Tokio runtime. The terminal gets its settings back when the returned
    /// `TerminalMode` is dropped.
    pub(crate) fn start() -> Result<(Arc<Self>, TerminalMode)> {
        let mode = TerminalMode::interrupt_as_character();
        let (tx, rx) = unbounded_channel();
        std::thread::Builder::new()
            .name("console".into())
            .spawn(move || read_terminal(tx))
            .map_err(|e| format_err!("cannot start the console thread: {e}"))?;
        let console = Self::new();
        tokio::spawn(route_input(console.clone(), rx));
        Ok((console, mode))
    }

    /// Makes a new app the foreground until the returned `Attachment` is dropped. After the
    /// terminal ended the app gets an input that is at its end already.
    pub(crate) fn attach(self: &Arc<Self>) -> (ConsoleStdin, Attachment) {
        let (data, rx) = unbounded_channel();
        let interrupt = Arc::new(Notify::new());
        let sink = Sink {
            data,
            interrupt: interrupt.clone(),
        };
        let id = self.update_with(|foreground| foreground.pushed(sink));
        let attachment = Attachment {
            console: self.clone(),
            id,
            interrupt,
        };
        (ConsoleStdin::new(rx), attachment)
    }

    fn lock(&self) -> MutexGuard<'_, Foreground<Sink>> {
        self.foreground
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, change: impl FnOnce(Foreground<Sink>) -> Foreground<Sink>) {
        self.update_with(|foreground| (change(foreground), ()));
    }

    /// Like `update`, and gives back what `change` returned next to the new value.
    fn update_with<R>(&self, change: impl FnOnce(Foreground<Sink>) -> (Foreground<Sink>, R)) -> R {
        let mut guard = self.lock();
        let (next, result) = change(std::mem::take(&mut *guard));
        *guard = next;
        result
    }

    fn deliver(&self, input: &Input) {
        // One lock for the routing and the marking, so that input behind a Ctrl-C finds the
        // interrupted app already marked.
        self.update(|foreground| {
            match foreground.route(input) {
                // A closed receiver means the app is ending; its input is not needed any more.
                Route::Send(sink, bytes) => drop(sink.data.send(bytes.to_vec())),
                Route::Interrupt(sink) => sink.interrupt.notify_one(),
                Route::Ignore => {}
            }
            match input {
                Input::Interrupt => foreground.interrupted(),
                Input::Data(_) => foreground,
            }
        });
    }
}

/// Keeps an app in the foreground. Dropping it removes that app, and only that one.
pub(crate) struct Attachment {
    console: Arc<Console>,
    id: AppId,
    interrupt: Arc<Notify>,
}

impl Attachment {
    /// Completes when the user pressed Ctrl-C while this app was in the foreground.
    pub(crate) async fn interrupted(&self) {
        self.interrupt.notified().await;
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        let id = self.id;
        self.console.update(|foreground| foreground.removed(id));
    }
}

async fn route_input(console: Arc<Console>, mut rx: UnboundedReceiver<Vec<u8>>) {
    while let Some(chunk) = rx.recv().await {
        split_input(&chunk)
            .iter()
            .for_each(|input| console.deliver(input));
    }
    // End of input: dropping the senders gives every app an end of stream, and so it does for
    // the apps that start later.
    console.update(Foreground::closed);
}

/// Blocking read loop of the reader thread. Ends at end of input or on a read error.
fn read_terminal(tx: UnboundedSender<Vec<u8>>) {
    let mut stdin = std::io::stdin().lock();
    let mut buffer = [0u8; 1024];
    loop {
        match stdin.read(&mut buffer) {
            Ok(0) => return,
            Ok(n) => {
                if tx.send(buffer[..n].to_vec()).is_err() {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// The terminal settings from before `Console::start` changed them, put back on drop.
pub(crate) struct TerminalMode(Option<libc::termios>);

impl TerminalMode {
    /// Switches off the kernel's signal characters and makes Ctrl-C end a line, so that a
    /// canonical `read` returns it at once. Only a terminal is changed (a pipe on a dev host has
    /// nothing to change). A failure is logged and the console goes on: PID 1 must not panic.
    fn interrupt_as_character() -> Self {
        // SAFETY: `isatty` only looks at fd 0.
        if unsafe { libc::isatty(0) } != 1 {
            return Self(None);
        }
        let Some(original) = read_termios() else {
            note("cannot read the terminal settings; Ctrl-C will not work");
            return Self(None);
        };
        let mut changed = original;
        changed.c_lflag &= !libc::ISIG;
        changed.c_cc[libc::VEOL] = INTERRUPT;
        if write_termios(&changed) {
            Self(Some(original))
        } else {
            note("cannot change the terminal settings; Ctrl-C will not work");
            Self(None)
        }
    }
}

impl Drop for TerminalMode {
    fn drop(&mut self) {
        if let Some(original) = &self.0 {
            if !write_termios(original) {
                note("cannot restore the terminal settings");
            }
        }
    }
}

fn read_termios() -> Option<libc::termios> {
    let mut termios = MaybeUninit::<libc::termios>::uninit();
    // SAFETY: `tcgetattr` writes a whole `termios` through the pointer, which is valid for it.
    let done = unsafe { libc::tcgetattr(0, termios.as_mut_ptr()) } == 0;
    // SAFETY: `tcgetattr` returned 0, so it has filled in the struct.
    done.then(|| unsafe { termios.assume_init() })
}

fn write_termios(termios: &libc::termios) -> bool {
    // SAFETY: `termios` is a valid reference for the call, which only reads it.
    unsafe { libc::tcsetattr(0, libc::TCSANOW, termios) == 0 }
}

/// Reports to stderr. `writeln!` instead of `eprintln!`: as PID 1 a closed stderr must not panic.
fn note(message: &str) {
    let _ = writeln!(std::io::stderr(), "jade-runtime: {message}");
}

/// The input of one app: what the console routed to it while it was in the foreground.
#[derive(Clone)]
pub struct ConsoleStdin(Arc<Mutex<Inbox>>);

/// Bytes received but not yet read by the guest (an I/O buffer).
struct Inbox {
    rx: UnboundedReceiver<Vec<u8>>,
    pending: Vec<u8>,
}

impl ConsoleStdin {
    /// The input made of what is sent to `rx`; it ends when every sender is gone.
    pub fn new(rx: UnboundedReceiver<Vec<u8>>) -> Self {
        Self(Arc::new(Mutex::new(Inbox {
            rx,
            pending: Vec::new(),
        })))
    }
}

impl IsTerminal for ConsoleStdin {
    fn is_terminal(&self) -> bool {
        true
    }
}

impl StdinStream for ConsoleStdin {
    fn async_stream(&self) -> Box<dyn AsyncRead + Send + Sync> {
        Box::new(self.clone())
    }
}

impl AsyncRead for ConsoleStdin {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let mut inbox = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if inbox.pending.is_empty() {
            match inbox.rx.poll_recv(cx) {
                Poll::Ready(Some(bytes)) => inbox.pending = bytes,
                // End of input: leave `buf` empty.
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
        let n = inbox.pending.len().min(buf.remaining());
        buf.put_slice(&inbox.pending[..n]);
        inbox.pending.drain(..n);
        Poll::Ready(Ok(()))
    }
}
