//! WASI 0.3 line echo: reads lines from `wasi:cli/stdin`, answers `echo: <line>` on
//! `wasi:cli/stdout`, and exits on `quit` or end of input. Used to test the terminal path of jade_os (docs/CONSOLE.md).

use wasip3::wit_bindgen::{StreamReader, StreamResult, StreamWriter};

wasip3::cli::command::export!(LineEcho);

const PROMPT: &str = "> ";
const QUIT: &str = "quit";
const CHUNK: usize = 256;
/// Longest line kept in memory; longer input is cut into lines of this size.
const MAX_LINE: usize = 4096;

struct LineEcho;

impl wasip3::exports::cli::run::Guest for LineEcho {
    async fn run() -> Result<(), ()> {
        let (tx, rx) = wasip3::wit_stream::new();
        let (written, ()) = futures::join!(
            async { wasip3::cli::stdout::write_via_stream(rx).await },
            session(tx)
        );
        written.map_err(|_| ())
    }
}

/// What to do with one input line.
#[derive(Debug, PartialEq)]
enum Reply {
    Echo(String),
    Quit,
}

fn reply(line: &[u8]) -> Reply {
    let line = decode(line);
    if line == QUIT {
        Reply::Quit
    } else {
        Reply::Echo(format!("echo: {line}\n"))
    }
}

/// Appends `chunk` to the unfinished input `pending`. Returns the replies to the lines that are now
/// complete, and the new unfinished input. Unfinished input that reaches `MAX_LINE` bytes is cut
/// into lines, so that a stream without newlines cannot grow the buffer without bound.
fn feed(pending: &[u8], chunk: &[u8]) -> (Vec<Reply>, Vec<u8>) {
    let input = [pending, chunk].concat();
    let (complete, rest) = match input.iter().rposition(|&b| b == b'\n') {
        None => (&input[..0], &input[..]),
        Some(last) => (&input[..last + 1], &input[last + 1..]),
    };
    let cut = rest.chunks_exact(MAX_LINE);
    let unfinished = cut.remainder().to_vec();
    let replies = complete
        .split_inclusive(|&b| b == b'\n')
        .map(|line| &line[..line.len() - 1])
        .chain(cut)
        .map(reply)
        .collect();
    (replies, unfinished)
}

/// The reply to the last line when input ends without a newline.
fn finish(pending: &[u8]) -> Option<Reply> {
    (!pending.is_empty()).then(|| reply(pending))
}

fn decode(line: &[u8]) -> String {
    String::from_utf8_lossy(line)
        .trim_end_matches('\r')
        .to_owned()
}

fn banner() -> &'static str {
    if wasip3::cli::terminal_stdin::get_terminal_stdin().is_some() {
        "line-echo: stdin is a terminal\n"
    } else {
        "line-echo: stdin is not a terminal\n"
    }
}

/// Talks with the user until `quit` or end of input. Dropping `out` at the end closes stdout.
async fn session(mut out: StreamWriter<u8>) {
    let (mut input, result) = wasip3::cli::stdin::read_via_stream();
    say(&mut out, banner()).await;
    say(&mut out, PROMPT).await;
    // The only mutable state: the unfinished line, kept between reads (an I/O buffer).
    let mut pending = Vec::new();
    while let Some(chunk) = read_chunk(&mut input).await {
        let (replies, rest) = feed(&pending, &chunk);
        if !answer(&mut out, replies).await {
            return;
        }
        pending = rest;
    }
    if !answer(&mut out, finish(&pending).into_iter().collect()).await {
        return;
    }
    let ending = match result.await {
        Ok(()) => "line-echo: eof\n",
        Err(_) => "line-echo: stdin read error\n",
    };
    say(&mut out, ending).await;
}

/// Writes the replies. Returns `false` after `quit`, when the session is over.
async fn answer(out: &mut StreamWriter<u8>, replies: Vec<Reply>) -> bool {
    for reply in replies {
        match reply {
            Reply::Quit => {
                say(out, "line-echo: bye\n").await;
                return false;
            }
            Reply::Echo(text) => {
                say(out, &text).await;
                say(out, PROMPT).await;
            }
        }
    }
    true
}

/// The next bytes from stdin, or `None` when the stream ended (end of input or a read error).
async fn read_chunk(input: &mut StreamReader<u8>) -> Option<Vec<u8>> {
    let (status, data) = input.read(Vec::with_capacity(CHUNK)).await;
    matches!(status, StreamResult::Complete(_)).then_some(data)
}

async fn say(out: &mut StreamWriter<u8>, text: &str) {
    // A closed stdout is not an error worth stopping for: there is nobody to tell.
    let _ = out.write_all(text.as_bytes().to_vec()).await;
}
