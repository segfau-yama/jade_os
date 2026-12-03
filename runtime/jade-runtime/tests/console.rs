use jade_runtime::console::{split_input, Foreground, Input, Route, INTERRUPT};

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

fn foreground(apps: &[&'static str]) -> Foreground<&'static str> {
    apps.iter()
        .fold(Foreground::new(), |stack, app| stack.pushed(app))
}

#[test]
fn data_goes_to_the_last_app_only() {
    let stack = foreground(&["shell", "child"]);
    let input = data(b"x\n");
    assert_eq!(stack.route(&input), Route::Send(&"child", b"x\n"));
}

#[test]
fn input_goes_back_to_the_shell_when_the_child_leaves() {
    let stack = foreground(&["shell", "child"]).popped();
    let input = data(b"x\n");
    assert_eq!(stack.route(&input), Route::Send(&"shell", b"x\n"));
    assert_eq!(stack.depth(), 1);
}

#[test]
fn ctrl_c_interrupts_a_child() {
    let stack = foreground(&["shell", "child"]);
    assert_eq!(stack.route(&Input::Interrupt), Route::Interrupt(&"child"));
}

#[test]
fn ctrl_c_never_interrupts_the_shell() {
    let stack = foreground(&["shell"]);
    assert_eq!(stack.route(&Input::Interrupt), Route::Ignore);
}

#[test]
fn nothing_is_routed_without_an_app() {
    let stack: Foreground<&str> = Foreground::new();
    assert_eq!(stack.route(&data(b"x")), Route::Ignore);
    assert_eq!(stack.route(&Input::Interrupt), Route::Ignore);
}
