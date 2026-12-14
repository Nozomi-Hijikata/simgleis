//! Isolated experiment. Construct HID messages without opening a device or sending input.
//! scripts/bench-direct.sh selects the C fixture or the active Xcode's SimulatorKit.
use anyhow::{Context, Result, ensure};
use std::{
    ffi::{CStr, CString, c_void},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr,
    time::Instant,
};

// 64-bit ABI used by the pinned SimNative HIDInjector. These private functions have
// no SDK header. Verify their signatures and allocation contract on Xcode updates.
#[repr(C)]
struct Point {
    x: f64,
    y: f64,
}
type Mouse =
    unsafe extern "C" fn(*const Point, *const Point, u32, i32, f64, f64, u32) -> *mut c_void;
type Key = unsafe extern "C" fn(u32, u32) -> *mut c_void;
type Bridge = unsafe extern "C" fn(Mouse, Key, i32, f64, f64) -> *mut c_void;

struct Image(*mut c_void);
impl Image {
    fn open(path: &Path) -> Result<Self> {
        ensure!(path.is_absolute(), "expected an absolute library path");
        let name = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: the experiment loads only the selected trusted images and pins them until exit.
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        ensure!(!handle.is_null(), "cannot load {}", path.display());
        Ok(Self(handle))
    }
    fn symbol(&self, name: &CStr) -> Result<*mut c_void> {
        // SAFETY: this image stays loaded and the symbol name is NUL terminated.
        let p = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        ensure!(!p.is_null(), "missing {name:?}");
        Ok(p)
    }
}
const BATCH: usize = 1000;
fn sample(mut make: impl FnMut(i32, f64, f64) -> *mut c_void) -> Result<f64> {
    let start = Instant::now();
    for i in 0..BATCH {
        let x = if i % 2 == 0 { 0.25 } else { 0.75 };
        let msg = make((i % 2 + 1) as i32, x, 1. - x);
        ensure!(!msg.is_null(), "message creation failed");
        // SAFETY: the pinned implementation frees every message not handed to a client.
        unsafe { libc::free(msg) }
    }
    Ok(start.elapsed().as_nanos() as f64 / BATCH as f64)
}
fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let kit = Image::open(Path::new(&args.next().context("missing framework")?))?;
    let shim = args
        .next()
        .map(|path| Image::open(Path::new(&path)))
        .transpose()?;
    // SAFETY: the two symbols match the signatures above on arm64 SimulatorKit
    // and in tests/indigo.c. The optional bridge is compiled from Direct.swift.
    let (mouse, key, bridge) = unsafe {
        (
            std::mem::transmute::<*mut c_void, Mouse>(
                kit.symbol(c"IndigoHIDMessageForMouseNSEvent")?,
            ),
            std::mem::transmute::<*mut c_void, Key>(
                kit.symbol(c"IndigoHIDMessageForKeyboardArbitrary")?,
            ),
            if let Some(shim) = shim {
                Some(std::mem::transmute::<*mut c_void, Bridge>(
                    shim.symbol(c"bench_make")?,
                ))
            } else {
                None
            },
        )
    };
    for (op, label) in [(0, "touch"), (2, "key")] {
        let mut times = [vec![], vec![]];
        for round in 0..110 {
            for index in [round % 2, 1 - round % 2] {
                // SAFETY: no callback escapes. Point is borrowed synchronously for the call.
                let ns = if index == 0 {
                    if op == 0 {
                        sample(|kind, x, y| unsafe {
                            mouse(&Point { x, y }, ptr::null(), 0x32, kind, 1., 1., 0)
                        })?
                    } else {
                        sample(|kind, _, _| unsafe { key(4, kind as u32) })?
                    }
                } else if let Some(make) = bridge {
                    sample(|kind, x, y| unsafe { make(mouse, key, op + kind, x, y) })?
                } else {
                    continue;
                };
                if round >= 10 {
                    times[index].push(ns)
                }
            }
        }
        for (path, mut data) in ["rust", "swift"].into_iter().zip(times) {
            if data.is_empty() {
                continue;
            }
            data.sort_by(f64::total_cmp);
            println!(
                "{path} {label} ns/message (batch mean) p50={:.2} p95={:.2} p99={:.2}",
                data[49], data[94], data[98]
            );
        }
    }
    Ok(())
}
