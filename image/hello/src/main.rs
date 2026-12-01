//! Minimal static binary used as PID 1 to verify the kernel boots user space.

use std::thread::sleep;
use std::time::Duration;

fn main() {
    println!("Hello from jade_os init (pid {})!", std::process::id());
    // PID 1 must not exit, otherwise the kernel panics.
    loop {
        sleep(Duration::from_secs(3600));
    }
}
