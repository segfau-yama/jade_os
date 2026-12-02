//! PID 1 of the INIT=input image: lists /dev/input/*, prints each device's name and supported event types,
//! then prints every `struct input_event` read from any device as
//! `input-probe: event dev=<name> type=<t> code=<c> value=<v>`. After `DONE_AFTER` events it prints
//! `input-probe: done` once and keeps reading.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

const DONE_AFTER: usize = 8;

/// `struct input_event` of Linux's `input.h` on 64-bit targets.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputEvent {
    sec: i64,
    usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

/// `_IOC(_IOC_READ, 'E', nr, len)`.
const fn eviocg(nr: u32, len: usize) -> libc::Ioctl {
    (2 << 30 | (len as u32) << 16 | (b'E' as u32) << 8 | nr) as libc::Ioctl
}

fn mount(fstype: &str, target: &str) {
    let _ = std::fs::create_dir_all(target);
    let (src, target) = (CString::new(fstype).unwrap(), CString::new(target).unwrap());
    // SAFETY: all pointers are valid NUL-terminated strings; the data argument is null.
    unsafe {
        libc::mount(
            src.as_ptr(),
            target.as_ptr(),
            src.as_ptr(),
            0,
            std::ptr::null(),
        )
    };
}

/// Runs a read-direction evdev ioctl that fills `buf`.
fn ioctl_read(file: &File, request: libc::Ioctl, buf: &mut [u8]) -> io::Result<()> {
    // SAFETY: `buf` is writable for the `len` bytes encoded in `request`.
    if unsafe { libc::ioctl(file.as_raw_fd(), request, buf.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct Device {
    name: String,
    file: File,
}

fn open_device(path: &str) -> io::Result<Device> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    let mut name = [0u8; 128];
    ioctl_read(&file, eviocg(0x06, name.len()), &mut name)?;
    let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    let name = String::from_utf8_lossy(&name[..len]).into_owned();

    // EVIOCGBIT(0): bitmap of supported event types (bit 1 = EV_KEY, 2 = EV_REL, 3 = EV_ABS).
    let mut types = [0u8; 4];
    ioctl_read(&file, eviocg(0x20, types.len()), &mut types)?;
    println!(
        "input-probe: device {path} name=\"{name}\" evbits=0x{:08x}",
        u32::from_le_bytes(types)
    );
    Ok(Device { name, file })
}

fn list_devices() -> Vec<Device> {
    let mut paths: Vec<String> = std::fs::read_dir("/dev/input")
        .map(|dir| {
            dir.flatten()
                .map(|e| e.path().display().to_string())
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    println!("input-probe: found {} node(s): {paths:?}", paths.len());
    paths
        .iter()
        .filter_map(|p| match open_device(p) {
            Ok(dev) => Some(dev),
            Err(e) => {
                println!("input-probe: error {p}: {e}");
                None
            }
        })
        .collect()
}

fn main() {
    println!("input-probe: start");
    mount("devtmpfs", "/dev");
    mount("proc", "/proc");
    mount("sysfs", "/sys");
    let mut devices = list_devices();
    println!("input-probe: ready ({} device(s))", devices.len());

    let mut count = 0;
    loop {
        let mut fds: Vec<libc::pollfd> = devices
            .iter()
            .map(|d| libc::pollfd {
                fd: d.file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        // SAFETY: `fds` is a live array of `fds.len()` pollfd structs.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 1000) };
        if ready <= 0 {
            continue;
        }
        for (dev, fd) in devices.iter_mut().zip(&fds) {
            if fd.revents & libc::POLLIN == 0 {
                continue;
            }
            let mut buf = [0u8; size_of::<InputEvent>()];
            while dev.file.read_exact(&mut buf).is_ok() {
                // SAFETY: `buf` holds exactly one `InputEvent`, a plain-integer `repr(C)` struct.
                let ev: InputEvent = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
                println!(
                    "input-probe: event dev={} type={} code={} value={}",
                    dev.name, ev.type_, ev.code, ev.value
                );
                count += 1;
                if count == DONE_AFTER {
                    println!("input-probe: done");
                }
            }
        }
    }
}
