use std::future::poll_fn;
use std::pin::Pin;
use std::time::Duration;

use jade_runtime::console::{
    split_input, AppId, ConsoleStdin, Foreground, Input, Route, INTERRUPT,
};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::mpsc::unbounded_channel;

fn data(bytes: &[u8]) -> Input {
    Input::Data(bytes.to_vec())
}

#[test]
fn plain_input_is_one_data() {
    assert_eq!(split_input(b"hello\n"), [data(b"hello\n")]);
    assert_eq!(split_input(b""), []);
}

#[test]
fn ctrl_c_is_an_interrupt() {
    assert_eq!(split_input(&[INTERRUPT]), [Input::Interrupt]);
}

#[test]
fn the_unfinished_line_before_ctrl_c_is_dropped() {
    assert_eq!(split_input(b"abc\x03"), [Input::Interrupt]);
}

#[test]
fn complete_lines_before_ctrl_c_are_kept() {
    assert_eq!(
        split_input(b"one\ntwo\x03three\n"),
        [data(b"one\n"), Input::Interrupt, data(b"three\n")]
    );
}

#[test]
fn several_ctrl_c_are_several_interrupts() {
    assert_eq!(
        split_input(b"\x03\x03"),
        [Input::Interrupt, Input::Interrupt]
    );
}

/// The ids of the apps, in the order they were pushed.
fn foreground(apps: &[&'static str]) -> (Foreground<&'static str>, Vec<AppId>) {
    apps.iter()
        .fold((Foreground::new(), Vec::new()), |(stack, ids), app| {
            let (stack, id) = stack.pushed(app);
            (stack, ids.into_iter().chain([id]).collect())
        })
}

#[test]
fn data_goes_to_the_last_app_only() {
    let (stack, _) = foreground(&["shell", "child"]);
    let input = data(b"x\n");
    assert_eq!(stack.route(&input), Route::Send(&"child", b"x\n"));
}

#[test]
fn input_goes_back_to_the_shell_when_the_child_leaves() {
    let (stack, ids) = foreground(&["shell", "child"]);
    let stack = stack.removed(ids[1]);
    let input = data(b"x\n");
    assert_eq!(stack.route(&input), Route::Send(&"shell", b"x\n"));
    assert_eq!(stack.depth(), 1);
}

#[test]
fn an_app_removes_itself_even_when_it_is_not_the_last() {
    let (stack, ids) = foreground(&["shell", "first", "second"]);
    let stack = stack.removed(ids[1]);
    let input = data(b"x\n");
    assert_eq!(stack.route(&input), Route::Send(&"second", b"x\n"));
    assert_eq!(stack.depth(), 2);
}

#[test]
fn removing_an_unknown_app_changes_nothing() {
    let (stack, ids) = foreground(&["shell", "child"]);
    let stack = stack.removed(ids[1]).removed(ids[1]);
    assert_eq!(stack.depth(), 1);
}

#[test]
fn ctrl_c_interrupts_a_child() {
    let (stack, _) = foreground(&["shell", "child"]);
    assert_eq!(stack.route(&Input::Interrupt), Route::Interrupt(&"child"));
}

#[test]
fn ctrl_c_never_interrupts_the_shell() {
    let (stack, _) = foreground(&["shell"]);
    assert_eq!(stack.route(&Input::Interrupt), Route::Ignore);
}

#[test]
fn input_after_ctrl_c_goes_to_the_app_below_the_interrupted_one() {
    let (stack, _) = foreground(&["shell", "child"]);
    let stack = stack.interrupted();
    let input = data(b"next\n");
    assert_eq!(stack.route(&input), Route::Send(&"shell", b"next\n"));
    assert_eq!(stack.route(&Input::Interrupt), Route::Ignore);
}

#[test]
fn a_second_ctrl_c_reaches_the_next_nested_app() {
    // The known limit: before the first app has left, Ctrl-C goes on to its parent.
    let (stack, _) = foreground(&["shell", "child", "grandchild"]);
    let stack = stack.interrupted();
    assert_eq!(stack.route(&Input::Interrupt), Route::Interrupt(&"child"));
}

#[test]
fn nothing_is_routed_without_an_app() {
    let stack: Foreground<&str> = Foreground::new();
    assert_eq!(stack.route(&data(b"x")), Route::Ignore);
    assert_eq!(stack.route(&Input::Interrupt), Route::Ignore);
}

#[test]
fn a_closed_terminal_keeps_no_app_now_or_later() {
    let (stack, _) = foreground(&["shell", "child"]);
    let (stack, _) = stack.closed().pushed("late");
    assert_eq!(stack.depth(), 0);
    assert_eq!(stack.route(&data(b"x")), Route::Ignore);
}

/// Reads from `stdin` into a buffer of `size` bytes.
async fn read(stdin: &mut ConsoleStdin, size: usize) -> Vec<u8> {
    let mut storage = vec![0u8; size];
    let mut buf = ReadBuf::new(&mut storage);
    poll_fn(|cx| Pin::new(&mut *stdin).poll_read(cx, &mut buf))
        .await
        .unwrap();
    buf.filled().to_vec()
}

#[tokio::test]
async fn stdin_gives_what_was_sent_in_pieces_that_fit() {
    let (tx, rx) = unbounded_channel();
    let mut stdin = ConsoleStdin::new(rx);
    tx.send(b"hello\n".to_vec()).unwrap();
    tx.send(b"world\n".to_vec()).unwrap();
    assert_eq!(read(&mut stdin, 4).await, b"hell");
    assert_eq!(read(&mut stdin, 4).await, b"o\n");
    assert_eq!(read(&mut stdin, 64).await, b"world\n");
}

#[tokio::test]
async fn stdin_ends_when_the_senders_are_gone() {
    let (tx, rx) = unbounded_channel();
    let mut stdin = ConsoleStdin::new(rx);
    tx.send(b"last\n".to_vec()).unwrap();
    drop(tx);
    assert_eq!(read(&mut stdin, 64).await, b"last\n");
    assert_eq!(read(&mut stdin, 64).await, b"");
}

#[tokio::test]
async fn stdin_waits_while_nothing_was_sent() {
    let (_tx, rx) = unbounded_channel::<Vec<u8>>();
    let mut stdin = ConsoleStdin::new(rx);
    let waiting = tokio::time::timeout(Duration::from_millis(50), read(&mut stdin, 8)).await;
    assert!(waiting.is_err());
}
