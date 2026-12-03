//! WASI 0.3 line echo: reads lines from `wasi:cli/stdin`, answers `echo: <line>` on
//! `wasi:cli/stdout`, and exits on `quit`. Used to test the terminal path of jade_os (docs/CONSOLE.md).

use wasip3::wit_bindgen::{StreamReader, StreamResult, StreamWriter};

wasip3::cli::command::export!(LineEcho);

const PROMPT: &str = "> ";
const QUIT: &str = "quit";
const CHUNK: usize = 256;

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

fn reply(line: &str) -> Reply {
    if line == QUIT {
        Reply::Quit
    } else {
        Reply::Echo(format!("echo: {line}\n"))
    }
}

/// Splits `pending` into complete lines (without `\n` or `\r`) and the unfinished rest.
fn split_lines(pending: &[u8]) -> (Vec<String>, &[u8]) {
    match pending.iter().rposition(|&b| b == b'\n') {
        None => (Vec::new(), pending),
        Some(last) => {
            let lines = pending[..last].split(|&b| b == b'\n').map(decode).collect();
            (lines, &pending[last + 1..])
        }
    }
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
    let (mut input, _result) = wasip3::cli::stdin::read_via_stream();
    say(&mut out, banner()).await;
    say(&mut out, PROMPT).await;
    let mut pending = Vec::new();
    while let Some(chunk) = read_chunk(&mut input).await {
        pending.extend(chunk);
        let (lines, rest) = split_lines(&pending);
        let rest = rest.to_vec();
        for line in lines {
            match reply(&line) {
                Reply::Quit => return say(&mut out, "line-echo: bye\n").await,
                Reply::Echo(text) => {
                    say(&mut out, &text).await;
                    say(&mut out, PROMPT).await;
                }
            }
        }
        pending = rest;
    }
}

/// The next bytes from stdin, or `None` at end of input.
async fn read_chunk(input: &mut StreamReader<u8>) -> Option<Vec<u8>> {
    let (status, data) = input.read(Vec::with_capacity(CHUNK)).await;
    matches!(status, StreamResult::Complete(_)).then_some(data)
}

async fn say(out: &mut StreamWriter<u8>, text: &str) {
    // A closed stdout is not an error worth stopping for: there is nobody to tell.
    let _ = out.write_all(text.as_bytes().to_vec()).await;
}
