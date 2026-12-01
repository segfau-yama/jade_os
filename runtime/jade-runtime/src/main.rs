//! jade-runtime skeleton: runs as PID 1 on jade_os, or as a plain process on the host.

use std::thread::sleep;
use std::time::Duration;

fn main() {
    let pid = std::process::id();
    println!("jade-runtime started (pid {pid})");
    // PID 1 must not exit, otherwise the kernel panics.
    if pid == 1 {
        loop {
            sleep(Duration::from_secs(3600));
        }
    }
}
