//! Runs tiny components on Pulley (any host) and stops them by dropping the run, as the launcher
//! does on Ctrl-C.

use std::time::Duration;

use jade_engine::Target;
use jade_runtime::console::ConsoleStdin;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use jade_runtime::executor::Executor;
use jade_runtime::permission::{Permission, Stdio};
use jade_runtime::valid_component::ValidComponent;
use jade_runtime::valid_cwasm::ValidCwasm;

mod common;
use common::TempFile;

/// A command whose `run` is the body `run_body` (core wasm text, leaves the result on the stack).
fn command_wat(run_body: &str) -> String {
    format!(
        r#"(component
            (core module $m (func (export "run") (result i32) {run_body}))
            (core instance $c (instantiate $m))
            (func $run (result (result)) (canon lift (core func $c "run")))
            (instance $i (export "run" (func $run)))
            (export "wasi:cli/run@0.3.2" (instance $i)))"#
    )
}

/// A command that waits for the first bytes of stdin, then returns ok (an async export in the
/// callback style: it waits on a set that holds the pending read).
const READ_STDIN: &str = r#"(component
    (type $s (stream u8))
    (import "wasi:cli/stdin@0.3.2" (instance $stdin
        (type $e (enum "io" "illegal-byte-sequence" "pipe"))
        (export "error-code" (type $ec (eq $e)))
        (type $s (stream u8))
        (type $f (future (result (error $ec))))
        (type $t (tuple $s $f))
        (export "read-via-stream" (func (result $t)))))
    (core module $mem (memory (export "memory") 1))
    (core instance $memory (instantiate $mem))
    (alias export $stdin "read-via-stream" (func $read_stdin))
    (core func $lowered (canon lower (func $read_stdin) (memory (core memory $memory "memory"))))
    (core func $stream_read (canon stream.read $s async (memory (core memory $memory "memory"))))
    (core func $new_set (canon waitable-set.new))
    (core func $join (canon waitable.join))
    (core func $task_return (canon task.return (result (result))))
    (core module $m
        (import "" "read-via-stream" (func $stdin (param i32)))
        (import "" "stream.read" (func $read (param i32 i32 i32) (result i32)))
        (import "" "waitable-set.new" (func $new_set (result i32)))
        (import "" "waitable.join" (func $join (param i32 i32)))
        (import "" "task.return" (func $task_return (param i32)))
        (import "mem" "memory" (memory 1))
        (func (export "run") (result i32) (local $stream i32) (local $set i32)
            (call $stdin (i32.const 0))
            (local.set $stream (i32.load (i32.const 0)))
            (drop (call $read (local.get $stream) (i32.const 16) (i32.const 16)))
            (local.set $set (call $new_set))
            (call $join (local.get $stream) (local.get $set))
            ;; wait for an event on the set (code 2 in the low bits, the set above them)
            (i32.or (i32.const 2) (i32.shl (local.get $set) (i32.const 4))))
        (func (export "callback") (param i32 i32 i32) (result i32)
            (call $task_return (i32.const 0))
            (i32.const 0)))
    (core instance $c (instantiate $m
        (with "" (instance
            (export "read-via-stream" (func $lowered))
            (export "stream.read" (func $stream_read))
            (export "waitable-set.new" (func $new_set))
            (export "waitable.join" (func $join))
            (export "task.return" (func $task_return))))
        (with "mem" (instance $memory))))
    (func $run async (result (result)) (canon lift (core func $c "run") async (callback (core func $c "callback"))))
    (instance $i (export "run" (func $run)))
    (export "wasi:cli/run@0.3.2" (instance $i)))"#;

const RETURNS_OK: &str = "i32.const 0";
const BUSY_LOOP: &str = "(loop $l (br $l)) i32.const 0";

fn load(executor: &Executor, wat: &str) -> ValidComponent {
    let engine = jade_engine::engine(Target::Pulley).unwrap();
    let cwasm = engine.precompile_component(wat.as_bytes()).unwrap();
    let file = TempFile::with_contents("command.cwasm", &cwasm);
    executor
        .load(ValidCwasm::read(file.path()).unwrap())
        .unwrap()
}

fn no_permission() -> Permission {
    Permission::load("/nonexistent/app.cwasm")
}

#[tokio::test]
async fn a_command_runs_without_the_ticker() {
    let executor = Executor::with_target(Target::Pulley).unwrap();
    assert!(!executor.is_ticking());
    let component = load(&executor, &command_wat(RETURNS_OK));
    let result = executor
        .run(&component, &no_permission(), Stdio::Inherit)
        .await;
    assert!(result.is_ok(), "{result:?}");
}

fn interruptible_executor() -> Executor {
    let executor = Executor::with_target(Target::Pulley)
        .unwrap()
        .with_ticker()
        .unwrap();
    assert!(executor.is_ticking());
    executor
}

/// An input that stays open and silent, as a terminal where nobody types.
fn silent_stdin() -> (UnboundedSender<Vec<u8>>, Stdio) {
    let (tx, rx) = unbounded_channel();
    let stdio = Stdio::Console {
        stdin: ConsoleStdin::new(rx),
        args: Vec::new(),
    };
    (tx, stdio)
}

/// Starts the app and drops the run after a while, as the launcher does on Ctrl-C. Returns
/// whether it was still running (and so was stopped by the drop).
async fn stopped_by_drop(executor: &Executor, component: &ValidComponent, stdio: Stdio) -> bool {
    let permission = no_permission();
    let run = executor.run(component, &permission, stdio);
    tokio::time::timeout(Duration::from_millis(300), run)
        .await
        .is_err()
}

#[tokio::test]
async fn a_loop_is_stopped_by_dropping_the_run_and_the_next_run_works() {
    let executor = interruptible_executor();
    let looping = load(&executor, &command_wat(BUSY_LOOP));
    let quick = load(&executor, &command_wat(RETURNS_OK));
    assert!(stopped_by_drop(&executor, &looping, Stdio::Inherit).await);
    let result = executor.run(&quick, &no_permission(), Stdio::Inherit).await;
    assert!(result.is_ok(), "{result:?}");
}

#[tokio::test]
async fn a_command_waiting_for_stdin_is_stopped_by_dropping_the_run() {
    let executor = interruptible_executor();
    let waiting = load(&executor, READ_STDIN);
    let quick = load(&executor, &command_wat(RETURNS_OK));
    let (_tx, stdio) = silent_stdin();
    assert!(stopped_by_drop(&executor, &waiting, stdio).await);
    let result = executor.run(&quick, &no_permission(), Stdio::Inherit).await;
    assert!(result.is_ok(), "{result:?}");
}

#[tokio::test]
async fn the_same_app_can_be_stopped_and_started_again() {
    let executor = interruptible_executor();
    let looping = load(&executor, &command_wat(BUSY_LOOP));
    let waiting = load(&executor, READ_STDIN);
    for _ in 0..3 {
        assert!(stopped_by_drop(&executor, &looping, Stdio::Inherit).await);
        let (_tx, stdio) = silent_stdin();
        assert!(stopped_by_drop(&executor, &waiting, stdio).await);
    }
}

#[tokio::test]
async fn a_command_reads_the_console_input() {
    let executor = Executor::with_target(Target::Pulley).unwrap();
    let waiting = load(&executor, READ_STDIN);
    let (tx, stdio) = silent_stdin();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        tx.send(b"x".to_vec()).unwrap();
    });
    let result = executor.run(&waiting, &no_permission(), stdio).await;
    assert!(result.is_ok(), "{result:?}");
}
