//! PID 1 of the INIT=drm image: probes the guest's DRM uAPI and prints a result table on the serial console.
//! Every line has the form `drm-probe: <node> <item> <result>`; the run ends with `drm-probe: done`.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::thread::sleep;
use std::time::Duration;

/// `_IOWR('d', nr, size)` of Linux's `drm.h` (all probed ioctls are read/write).
const fn drm_iowr(nr: u32, size: usize) -> libc::Ioctl {
    (3 << 30 | (size as u32) << 16 | (b'd' as u32) << 8 | nr) as libc::Ioctl
}

#[repr(C)]
struct Version {
    major: i32,
    minor: i32,
    patch: i32,
    name_len: usize,
    name: *mut u8,
    date_len: usize,
    date: *mut u8,
    desc_len: usize,
    desc: *mut u8,
}

#[repr(C)]
#[derive(Default)]
struct GetCap {
    capability: u64,
    value: u64,
}

#[repr(C)]
#[derive(Default)]
struct CreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

/// `struct drm_prime_handle`.
#[repr(C)]
#[derive(Default)]
struct PrimeHandle {
    handle: u32,
    flags: u32,
    fd: i32,
}

/// `struct drm_syncobj_create` and `drm_gem_close` (handle plus flags/padding).
#[repr(C)]
#[derive(Default)]
struct HandlePair {
    handle: u32,
    flags_or_pad: u32,
}

const CAPS: [(&str, u64); 13] = [
    ("DUMB_BUFFER", 0x1),
    ("VBLANK_HIGH_CRTC", 0x2),
    ("DUMB_PREFERRED_DEPTH", 0x3),
    ("DUMB_PREFER_SHADOW", 0x4),
    ("PRIME", 0x5),
    ("TIMESTAMP_MONOTONIC", 0x6),
    ("ASYNC_PAGE_FLIP", 0x7),
    ("CURSOR_WIDTH", 0x8),
    ("ADDFB2_MODIFIERS", 0x10),
    ("PAGE_FLIP_TARGET", 0x11),
    ("CRTC_IN_VBLANK_EVENT", 0x12),
    ("SYNCOBJ", 0x13),
    ("SYNCOBJ_TIMELINE", 0x14),
];

fn errno_name(e: i32) -> String {
    match e {
        libc::EPERM => "EPERM".into(),
        libc::ENOENT => "ENOENT".into(),
        libc::EBADF => "EBADF".into(),
        libc::ENOMEM => "ENOMEM".into(),
        libc::EACCES => "EACCES".into(),
        libc::ENODEV => "ENODEV".into(),
        libc::EINVAL => "EINVAL".into(),
        libc::ENOTTY => "ENOTTY".into(),
        libc::ENOSYS => "ENOSYS".into(),
        libc::EOPNOTSUPP => "EOPNOTSUPP".into(),
        _ => format!("errno{e}"),
    }
}

fn report(node: &str, item: &str, result: Result<String, i32>) {
    match result {
        Ok(v) if v.is_empty() => println!("drm-probe: {node} {item} OK"),
        Ok(v) => println!("drm-probe: {node} {item} OK {v}"),
        Err(e) => println!("drm-probe: {node} {item} {}", errno_name(e)),
    }
}

fn last_errno() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn ioctl<T>(fd: &File, request: libc::Ioctl, arg: &mut T) -> Result<(), i32> {
    // SAFETY: `arg` is a live, exclusively borrowed `repr(C)` struct of the size encoded in `request`.
    let ret = unsafe { libc::ioctl(fd.as_raw_fd(), request, arg as *mut T) };
    if ret < 0 {
        Err(last_errno())
    } else {
        Ok(())
    }
}

fn mount(fstype: &str, target: &str) {
    // The initramfs has no mount points besides /dev.
    let _ = std::fs::create_dir_all(target);
    let (src, target) = (CString::new(fstype).unwrap(), CString::new(target).unwrap());
    // SAFETY: all pointers are valid NUL-terminated strings; the data argument is null.
    let ret = unsafe {
        libc::mount(
            src.as_ptr(),
            target.as_ptr(),
            src.as_ptr(),
            0,
            std::ptr::null(),
        )
    };
    let result = if ret < 0 {
        Err(last_errno())
    } else {
        Ok(String::new())
    };
    report("system", &format!("mount {fstype}"), result);
}

fn list_dir(path: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn probe_version(node: &str, fd: &File) {
    let mut name = [0u8; 64];
    let mut v = Version {
        major: 0,
        minor: 0,
        patch: 0,
        name_len: name.len(),
        name: name.as_mut_ptr(),
        date_len: 0,
        date: std::ptr::null_mut(),
        desc_len: 0,
        desc: std::ptr::null_mut(),
    };
    let result = ioctl(fd, drm_iowr(0x00, size_of::<Version>()), &mut v).map(|()| {
        let n = v.name_len.min(name.len());
        format!(
            "{} {}.{}.{}",
            String::from_utf8_lossy(&name[..n]),
            v.major,
            v.minor,
            v.patch
        )
    });
    report(node, "VERSION", result);
}

fn probe_dumb_and_prime(node: &str, fd: &File) {
    let mut dumb = CreateDumb {
        height: 16,
        width: 16,
        bpp: 32,
        ..Default::default()
    };
    let created = ioctl(fd, drm_iowr(0xb2, size_of::<CreateDumb>()), &mut dumb);
    report(
        node,
        "MODE_CREATE_DUMB",
        created.map(|()| format!("handle={} size={}", dumb.handle, dumb.size)),
    );
    // Without a GEM object the remaining calls still run, with handle 0, to show the error each path gives.
    let mut map = MapDumb {
        handle: dumb.handle,
        ..Default::default()
    };
    let mapped = ioctl(fd, drm_iowr(0xb3, size_of::<MapDumb>()), &mut map).and_then(|()| {
        // SAFETY: a fresh shared mapping at a kernel-chosen address; it is unmapped right after the check.
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                dumb.size as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                map.offset as libc::off_t,
            )
        };
        if p == libc::MAP_FAILED {
            return Err(last_errno());
        }
        // SAFETY: `p` maps `dumb.size` bytes read/write, and is unmapped with the same length.
        unsafe {
            (p as *mut u8).write_volatile(0xA5);
            let ok = (p as *const u8).read_volatile() == 0xA5;
            libc::munmap(p, dumb.size as usize);
            ok.then_some(()).ok_or(libc::EIO)
        }
    });
    report(node, "MAP_DUMB+mmap", mapped.map(|()| String::new()));

    let mut prime = PrimeHandle {
        handle: dumb.handle,
        flags: libc::O_CLOEXEC as u32,
        fd: -1,
    };
    let exported = ioctl(fd, drm_iowr(0x2d, size_of::<PrimeHandle>()), &mut prime);
    report(
        node,
        "PRIME_HANDLE_TO_FD",
        exported.map(|()| format!("fd={}", prime.fd)),
    );
    let mut import = PrimeHandle {
        handle: 0,
        flags: 0,
        fd: prime.fd,
    };
    let imported = ioctl(fd, drm_iowr(0x2e, size_of::<PrimeHandle>()), &mut import);
    report(
        node,
        "PRIME_FD_TO_HANDLE",
        imported.map(|()| format!("handle={}", import.handle)),
    );

    let mut close = HandlePair {
        handle: dumb.handle,
        flags_or_pad: 0,
    };
    // `drm_gem_close` is `_IOW`, not `_IOWR`: request 0x40086409.
    let closed = ioctl(fd, 0x4008_6409, &mut close);
    report(node, "GEM_CLOSE", closed.map(|()| String::new()));
}

fn probe_syncobj(node: &str, fd: &File) {
    let mut create = HandlePair::default();
    let created = ioctl(fd, drm_iowr(0xbf, size_of::<HandlePair>()), &mut create);
    report(
        node,
        "SYNCOBJ_CREATE",
        created.map(|()| format!("handle={}", create.handle)),
    );
}

fn probe_poll(node: &str, fd: &File) {
    let mut pfd = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid `pollfd`; a zero timeout makes the call non-blocking.
    let ret = unsafe { libc::poll(&mut pfd, 1, 0) };
    let result = if ret < 0 {
        Err(last_errno())
    } else {
        Ok(format!("ready={ret} revents={:#x}", pfd.revents))
    };
    report(node, "poll(POLLIN,0)", result);
}

fn probe_node(path: &str) {
    let node = path.rsplit('/').next().unwrap_or(path);
    let fd = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(fd) => {
            report(node, "open(O_RDWR)", Ok(String::new()));
            fd
        }
        Err(e) => return report(node, "open(O_RDWR)", Err(e.raw_os_error().unwrap_or(0))),
    };
    probe_version(node, &fd);
    for (name, cap) in CAPS {
        let mut c = GetCap {
            capability: cap,
            value: 0,
        };
        let result =
            ioctl(&fd, drm_iowr(0x0c, size_of::<GetCap>()), &mut c).map(|()| c.value.to_string());
        report(node, &format!("GET_CAP({name})"), result);
    }
    probe_dumb_and_prime(node, &fd);
    probe_syncobj(node, &fd);
    probe_poll(node, &fd);
}

fn main() {
    println!("drm-probe: start");
    mount("devtmpfs", "/dev");
    mount("proc", "/proc");
    mount("sysfs", "/sys");
    let dev: Vec<String> = list_dir("/dev")
        .into_iter()
        .filter(|n| !n.starts_with("tty"))
        .collect();
    println!("drm-probe: /dev entries (without tty*): {dev:?}");
    let nodes = list_dir("/dev/dri");
    println!("drm-probe: /dev/dri entries: {nodes:?}");
    println!(
        "drm-probe: /sys/class/drm entries: {:?}",
        list_dir("/sys/class/drm")
    );
    println!(
        "drm-probe: /lib/firmware entries: {:?}",
        list_dir("/lib/firmware")
    );
    if nodes.is_empty() {
        println!("drm-probe: no DRM node (/dev/dri is missing or empty)");
    }
    for n in &nodes {
        probe_node(&format!("/dev/dri/{n}"));
    }
    println!("drm-probe: done");
    // PID 1 must not exit, otherwise the kernel panics.
    loop {
        sleep(Duration::from_secs(3600));
    }
}
