//! PID 1 of the INIT=fb image: draws a test pattern on the screen through KMS (simpledrm on the boot
//! framebuffer) and keeps it there. Prints `fb-demo: drawn WxH` on the serial console when done.
//! Pattern: left half red, right half blue, a white rectangle (the middle half of both axes) on top.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::thread::sleep;
use std::time::Duration;

/// `_IOWR('d', nr, size)` of Linux's `drm.h`.
const fn drm_iowr(nr: u32, size: usize) -> libc::Ioctl {
    (3 << 30 | (size as u32) << 16 | (b'd' as u32) << 8 | nr) as libc::Ioctl
}

/// `struct drm_mode_modeinfo`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ModeInfo {
    clock: u32,
    hdisplay: u16,
    hsync_start: u16,
    hsync_end: u16,
    htotal: u16,
    hskew: u16,
    vdisplay: u16,
    vsync_start: u16,
    vsync_end: u16,
    vtotal: u16,
    vscan: u16,
    vrefresh: u32,
    flags: u32,
    type_: u32,
    name: [u8; 32],
}

/// `struct drm_mode_card_res`.
#[repr(C)]
#[derive(Default)]
struct Resources {
    fb_ids: u64,
    crtc_ids: u64,
    connector_ids: u64,
    encoder_ids: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}

/// `struct drm_mode_get_connector`.
#[repr(C)]
#[derive(Default)]
struct Connector {
    encoders: u64,
    modes: u64,
    props: u64,
    prop_values: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_width: u32,
    mm_height: u32,
    subpixel: u32,
    pad: u32,
}

/// `struct drm_mode_create_dumb`.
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

/// `struct drm_mode_map_dumb`.
#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

/// `struct drm_mode_fb_cmd`.
#[repr(C)]
#[derive(Default)]
struct AddFb {
    fb_id: u32,
    width: u32,
    height: u32,
    pitch: u32,
    bpp: u32,
    depth: u32,
    handle: u32,
}

/// `struct drm_mode_crtc`.
#[repr(C)]
#[derive(Default)]
struct Crtc {
    set_connectors: u64,
    count_connectors: u32,
    crtc_id: u32,
    fb_id: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: ModeInfo,
}

const GETRESOURCES: libc::Ioctl = drm_iowr(0xa0, size_of::<Resources>());
const SETCRTC: libc::Ioctl = drm_iowr(0xa2, size_of::<Crtc>());
const GETCONNECTOR: libc::Ioctl = drm_iowr(0xa7, size_of::<Connector>());
const ADDFB: libc::Ioctl = drm_iowr(0xae, size_of::<AddFb>());
const CREATE_DUMB: libc::Ioctl = drm_iowr(0xb2, size_of::<CreateDumb>());
const MAP_DUMB: libc::Ioctl = drm_iowr(0xb3, size_of::<MapDumb>());

const RED: u32 = 0x00ff_0000;
const BLUE: u32 = 0x0000_00ff;
const WHITE: u32 = 0x00ff_ffff;

/// An error message naming the failed step and the OS error.
fn fail(step: &str) -> String {
    format!("{step}: {}", io::Error::last_os_error())
}

fn ioctl<T>(fd: &File, request: libc::Ioctl, arg: &mut T, step: &str) -> Result<(), String> {
    // SAFETY: `arg` is a live, exclusively borrowed `repr(C)` struct of the size encoded in `request`.
    if unsafe { libc::ioctl(fd.as_raw_fd(), request, arg as *mut T) } < 0 {
        return Err(fail(step));
    }
    Ok(())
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

/// The color of pixel (x, y) in a `w` x `h` frame.
fn pattern(x: u32, y: u32, w: u32, h: u32) -> u32 {
    if (w / 4..w - w / 4).contains(&x) && (h / 4..h - h / 4).contains(&y) {
        WHITE
    } else if x < w / 2 {
        RED
    } else {
        BLUE
    }
}

fn draw() -> Result<(u32, u32), String> {
    let fd = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/dri/card0")
        .map_err(|e| format!("open /dev/dri/card0: {e}"))?;

    // Each query runs twice: the first call returns the counts, the second fills the arrays.
    let mut res = Resources::default();
    ioctl(&fd, GETRESOURCES, &mut res, "GETRESOURCES")?;
    let mut crtcs = vec![0u32; res.count_crtcs as usize];
    let mut connectors = vec![0u32; res.count_connectors as usize];
    res.crtc_ids = crtcs.as_mut_ptr() as u64;
    res.connector_ids = connectors.as_mut_ptr() as u64;
    res.count_fbs = 0;
    res.count_encoders = 0;
    ioctl(&fd, GETRESOURCES, &mut res, "GETRESOURCES(ids)")?;
    let (&crtc_id, &connector_id) = crtcs
        .first()
        .zip(connectors.first())
        .ok_or("no CRTC or connector")?;

    let mut conn = Connector {
        connector_id,
        ..Default::default()
    };
    ioctl(&fd, GETCONNECTOR, &mut conn, "GETCONNECTOR")?;
    let mut modes = vec![ModeInfo::default(); conn.count_modes as usize];
    conn.modes = modes.as_mut_ptr() as u64;
    conn.count_props = 0;
    conn.count_encoders = 0;
    ioctl(&fd, GETCONNECTOR, &mut conn, "GETCONNECTOR(modes)")?;
    let mode = *modes.first().ok_or("connector has no mode")?;
    let (w, h) = (mode.hdisplay as u32, mode.vdisplay as u32);

    let mut dumb = CreateDumb {
        width: w,
        height: h,
        bpp: 32,
        ..Default::default()
    };
    ioctl(&fd, CREATE_DUMB, &mut dumb, "CREATE_DUMB")?;
    let mut fb = AddFb {
        width: w,
        height: h,
        pitch: dumb.pitch,
        bpp: 32,
        depth: 24,
        handle: dumb.handle,
        ..Default::default()
    };
    ioctl(&fd, ADDFB, &mut fb, "ADDFB")?;
    let mut map = MapDumb {
        handle: dumb.handle,
        ..Default::default()
    };
    ioctl(&fd, MAP_DUMB, &mut map, "MAP_DUMB")?;

    let len = dumb.size as usize;
    // SAFETY: a fresh shared mapping at a kernel-chosen address; it stays mapped for the process lifetime.
    let p = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd.as_raw_fd(),
            map.offset as libc::off_t,
        )
    };
    if p == libc::MAP_FAILED {
        return Err(fail("mmap"));
    }
    // SAFETY: `p` maps `len` bytes read/write and is not aliased.
    let buf = unsafe { std::slice::from_raw_parts_mut(p as *mut u8, len) };
    for y in 0..h {
        let row = &mut buf[(y * dumb.pitch) as usize..][..(w * 4) as usize];
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&pattern(x as u32, y, w, h).to_le_bytes());
        }
    }

    let mut crtc = Crtc {
        set_connectors: &connector_id as *const u32 as u64,
        count_connectors: 1,
        crtc_id,
        fb_id: fb.fb_id,
        mode_valid: 1,
        mode,
        ..Default::default()
    };
    ioctl(&fd, SETCRTC, &mut crtc, "SETCRTC")?;
    // The mapping and the DRM file must stay open: dropping them would release the framebuffer.
    std::mem::forget(fd);
    Ok((w, h))
}

fn main() {
    println!("fb-demo: start");
    mount("devtmpfs", "/dev");
    match draw() {
        Ok((w, h)) => println!("fb-demo: drawn {w}x{h}"),
        Err(e) => println!("fb-demo: error {e}"),
    }
    // PID 1 must not exit, otherwise the kernel panics.
    loop {
        sleep(Duration::from_secs(3600));
    }
}
