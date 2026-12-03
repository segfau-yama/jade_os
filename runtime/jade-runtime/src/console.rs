//! The terminal: one thread reads it, and the input goes to the foreground app only.

use std::io::Read;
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

/// The apps that read the terminal, the last one being the foreground. The first (the shell)
/// cannot be interrupted: there is nothing to go back to.
#[derive(Debug)]
pub struct Foreground<T>(Vec<T>);

impl<T> Foreground<T> {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn pushed(self, app: T) -> Self {
        Self(self.0.into_iter().chain([app]).collect())
    }

    pub fn popped(mut self) -> Self {
        self.0.pop();
        self
    }

    pub fn depth(&self) -> usize {
        self.0.len()
    }

    pub fn route<'a>(&'a self, input: &'a Input) -> Route<'a, T> {
        match (self.0.last(), input) {
            (Some(app), Input::Data(bytes)) => Route::Send(app, bytes),
            (Some(app), Input::Interrupt) if self.0.len() > 1 => Route::Interrupt(app),
            _ => Route::Ignore,
        }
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
pub struct Console {
    // Replaced as a whole on every change (`Foreground` is a value); the lock only orders the
    // replacements between the reader task and the apps that start and end.
    foreground: Mutex<Foreground<Sink>>,
}

impl Console {
    /// Turns the kernel's Ctrl-C handling off, starts the reader thread and the task that routes
    /// its input. Needs a Tokio runtime.
    pub fn start() -> Result<Arc<Self>> {
        disable_signals();
        let (tx, rx) = unbounded_channel();
        std::thread::Builder::new()
            .name("console".into())
            .spawn(move || read_terminal(tx))
            .map_err(|e| format_err!("cannot start the console thread: {e}"))?;
        let console = Arc::new(Self {
            foreground: Mutex::new(Foreground::new()),
        });
        tokio::spawn(route_input(console.clone(), rx));
        Ok(console)
    }

    /// Makes a new app the foreground until the returned `Attachment` is dropped.
    pub(crate) fn attach(self: &Arc<Self>) -> (ConsoleStdin, Attachment) {
        let (data, rx) = unbounded_channel();
        let interrupt = Arc::new(Notify::new());
        let sink = Sink {
            data,
            interrupt: interrupt.clone(),
        };
        self.update(|foreground| foreground.pushed(sink));
        let attachment = Attachment {
            console: self.clone(),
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
        let mut guard = self.lock();
        let current = std::mem::take(&mut *guard);
        *guard = change(current);
    }

    fn deliver(&self, input: &Input) {
        match self.lock().route(input) {
            // A closed receiver means the app is ending; its input is not needed any more.
            Route::Send(sink, bytes) => drop(sink.data.send(bytes.to_vec())),
            Route::Interrupt(sink) => sink.interrupt.notify_one(),
            Route::Ignore => {}
        }
    }
}

/// Keeps an app in the foreground. Dropping it gives the terminal back to the previous app.
pub(crate) struct Attachment {
    console: Arc<Console>,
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
        self.console.update(Foreground::popped);
    }
}

async fn route_input(console: Arc<Console>, mut rx: UnboundedReceiver<Vec<u8>>) {
    while let Some(chunk) = rx.recv().await {
        split_input(&chunk)
            .iter()
            .for_each(|input| console.deliver(input));
    }
    // End of input: dropping the senders gives every app an end of stream.
    console.update(|_| Foreground::new());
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

/// Switches off the kernel's signal characters and makes Ctrl-C end a line, so that a canonical
/// `read` returns it at once. Best effort: without a terminal (a pipe on a dev host) there is
/// nothing to change.
fn disable_signals() {
    // SAFETY: `termios` is plain data that `tcgetattr` fills in; both calls only use fd 0 and the
    // local struct, and a failure is reported through the return value.
    unsafe {
        let mut termios: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(0, &mut termios) != 0 {
            return;
        }
        termios.c_lflag &= !libc::ISIG;
        termios.c_cc[libc::VEOL] = INTERRUPT;
        libc::tcsetattr(0, libc::TCSANOW, &termios);
    }
}

/// The input of one app: what the console routed to it while it was in the foreground.
#[derive(Clone)]
pub(crate) struct ConsoleStdin(Arc<Mutex<Inbox>>);

/// Bytes received but not yet read by the guest (an I/O buffer).
struct Inbox {
    rx: UnboundedReceiver<Vec<u8>>,
    pending: Vec<u8>,
}

impl ConsoleStdin {
    fn new(rx: UnboundedReceiver<Vec<u8>>) -> Self {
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
