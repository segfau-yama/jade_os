//! WASI 0.3 shell: reads lines from `wasi:cli/stdin`, runs built-in commands, and starts other apps
//! through `jade:process/launcher` (docs/SHELL.md).

mod launcher;

use launcher::jade::process::launcher::{apps, run, ErrorCode, ExitStatus};
use wasip3::wit_bindgen::{StreamReader, StreamResult, StreamWriter};

wasip3::cli::command::export!(Shell);

const PROMPT: &str = "jade> ";
const CHUNK: usize = 256;
/// Longest line kept in memory; longer input is cut into lines of this size.
const MAX_LINE: usize = 4096;
const HELP: &str = "commands:\n  help        show this text\n  apps        list the apps\n  exit        leave the shell\n  <app> [args...]  run an app (Ctrl-C stops it)\n";

struct Shell;

impl wasip3::exports::cli::run::Guest for Shell {
    async fn run() -> Result<(), ()> {
        let (tx, rx) = wasip3::wit_stream::new();
        let (written, ()) = futures::join!(
            async { wasip3::cli::stdout::write_via_stream(rx).await },
            session(tx)
        );
        written.map_err(|_| ())
    }
}

/// One line of input, understood.
#[derive(Debug, PartialEq)]
enum Command<'a> {
    Empty,
    Help,
    Apps,
    Exit,
    Run { name: &'a str, args: Vec<&'a str> },
}

/// Splits a line at whitespace (no quoting yet). The first word is the command or the app name.
fn parse(line: &str) -> Command<'_> {
    let mut words = line.split_whitespace();
    match words.next() {
        None => Command::Empty,
        Some("help") => Command::Help,
        Some("apps") => Command::Apps,
        Some("exit") => Command::Exit,
        Some(name) => Command::Run {
            name,
            args: words.collect(),
        },
    }
}

/// Appends `chunk` to the unfinished input `pending`. Returns the complete lines (without the line
/// end), and the new unfinished input. Unfinished input that reaches `MAX_LINE` bytes is cut into
/// lines, so that a stream without newlines cannot grow the buffer without bound.
fn split_lines(pending: &[u8], chunk: &[u8]) -> (Vec<String>, Vec<u8>) {
    let input = [pending, chunk].concat();
    let (complete, rest) = match input.iter().rposition(|&b| b == b'\n') {
        None => (&input[..0], &input[..]),
        Some(last) => (&input[..=last], &input[last + 1..]),
    };
    let cut = rest.chunks_exact(MAX_LINE);
    let unfinished = cut.remainder().to_vec();
    let lines = complete
        .split_inclusive(|&b| b == b'\n')
        .map(|line| &line[..line.len() - 1])
        .chain(cut)
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect();
    (lines, unfinished)
}

/// What the shell says after an app ended or could not start.
fn report(name: &str, result: Result<ExitStatus, ErrorCode>) -> Option<String> {
    match result {
        Ok(ExitStatus::Success) => None,
        Ok(ExitStatus::Failure) => Some(format!("shell: {name}: failed\n")),
        Ok(ExitStatus::Interrupted) => Some(format!("shell: {name}: interrupted\n")),
        Err(ErrorCode::Denied) => Some(format!("shell: {name}: not allowed to start apps\n")),
        Err(ErrorCode::NotFound) => Some(format!("shell: {name}: not found\n")),
        Err(ErrorCode::Invalid) => Some(format!("shell: {name}: not a valid app\n")),
        Err(ErrorCode::Busy) => Some(format!("shell: {name}: another app is running\n")),
        Err(ErrorCode::TooDeep) => Some(format!("shell: {name}: apps are nested too deep\n")),
    }
}

/// Reads and runs commands until `exit` or the end of input. Dropping `out` at the end closes stdout.
async fn session(mut out: StreamWriter<u8>) {
    let (mut input, _result) = wasip3::cli::stdin::read_via_stream();
    say(&mut out, "jade shell (type help)\n").await;
    say(&mut out, PROMPT).await;
    // The only mutable state: the unfinished line, kept between reads (an I/O buffer).
    let mut pending = Vec::new();
    while let Some(chunk) = read_chunk(&mut input).await {
        let (lines, rest) = split_lines(&pending, &chunk);
        pending = rest;
        for line in &lines {
            if !execute(&mut out, parse(line)).await {
                return;
            }
            say(&mut out, PROMPT).await;
        }
    }
}

/// Runs one command. Returns `false` after `exit`.
async fn execute(out: &mut StreamWriter<u8>, command: Command<'_>) -> bool {
    match command {
        Command::Empty => {}
        Command::Help => say(out, HELP).await,
        Command::Apps => say(out, &format!("{}\n", apps().join("\n"))).await,
        Command::Exit => return false,
        Command::Run { name, args } => {
            let args = args.into_iter().map(str::to_owned).collect();
            let result = run(name.to_owned(), args).await;
            if let Some(message) = report(name, result) {
                say(out, &message).await;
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
