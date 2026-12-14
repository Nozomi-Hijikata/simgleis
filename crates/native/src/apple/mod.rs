//! Objective-C objects stay on their device thread, except for CoreSimulator's
//! async completion handlers. Private selectors are resolved at runtime.
mod ax;
mod bridge;
mod hid;
mod video;

use super::{Op, Work};
use anyhow::{Context, Result, ensure};
use objc2::{
    class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyClass, AnyObject, Bool, Sel},
    sel,
};
use objc2_foundation::NSString;
use std::{
    ffi::{CStr, CString},
    path::Path,
    sync::{LazyLock, mpsc},
    time::Duration,
};
use tokio::sync::oneshot;
pub use video::stream;
type Obj = Retained<AnyObject>;

static ROOT: LazyLock<Result<String, String>> = LazyLock::new(|| {
    let output = std::process::Command::new("/usr/bin/xcode-select")
        .arg("-p")
        .output()
        .map_err(|e| e.to_string())?;
    let dir = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || !Path::new(&dir).is_absolute() {
        return Err("select a full Xcode installation".into());
    }
    for paths in [
        vec![
            "/Library/Developer/PrivateFrameworks/CoreSimulator.framework/CoreSimulator".into(),
            format!("{dir}/Library/PrivateFrameworks/CoreSimulator.framework/CoreSimulator"),
        ],
        vec![
            format!("{dir}/../SharedFrameworks/SimulatorKit.framework/SimulatorKit"),
            format!("{dir}/Library/PrivateFrameworks/SimulatorKit.framework/SimulatorKit"),
        ],
    ] {
        if !paths.iter().any(|p| load(p).is_ok()) {
            return Err(format!("could not load {}", paths[0]));
        }
    }
    Ok(dir)
});

fn load(path: &str) -> Result<()> {
    let path = CString::new(path)?;
    // SAFETY: only system or selected Xcode images. Keep them mapped for the process lifetime.
    ensure!(
        !unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) }.is_null(),
        "cannot load {path:?}"
    );
    Ok(())
}
pub fn check() -> Result<()> {
    ROOT.as_ref()
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!("{e}"))
}
fn class_named(name: &CStr) -> Result<&'static AnyClass> {
    AnyClass::get(name).with_context(|| format!("Xcode class unavailable: {name:?}"))
}
fn require(obj: &AnyObject, selector: Sel) -> Result<()> {
    let ok: Bool = unsafe { msg_send![obj,respondsToSelector:selector] };
    ensure!(ok.as_bool(), "unsupported Xcode selector {selector:?}");
    Ok(())
}
// KVC boxes scalars. Only use known properties of the validated framework objects.
fn value(obj: &AnyObject, key: &str) -> Option<Obj> {
    unsafe { msg_send![obj,valueForKey:&*NSString::from_str(key)] }
}
fn string(obj: &AnyObject) -> String {
    let description: Retained<NSString> = unsafe { msg_send![obj, description] };
    description.to_string()
}
fn items(array: &AnyObject) -> impl Iterator<Item = Obj> + '_ {
    let len: usize = unsafe { msg_send![array, count] };
    (0..len).map(move |i| unsafe { msg_send![array,objectAtIndex:i] })
}
fn device(id: &str) -> Result<Obj> {
    check()?;
    let class = class_named(c"SimServiceContext")?;
    let path = NSString::from_str(ROOT.as_ref().unwrap());
    let nil = std::ptr::null_mut::<*mut AnyObject>();
    // SAFETY: use the selected developer directory and default set, matching simctl.
    unsafe {
        let ctx: Option<Obj> =
            msg_send![class,sharedServiceContextForDeveloperDir:&*path,error:nil];
        let ctx = ctx.context("CoreSimulator service unavailable")?;
        let set: Option<Obj> = msg_send![&*ctx,defaultDeviceSetWithError:nil];
        let devices =
            value(&*set.context("no default device set")?, "devices").context("no devices")?;
        let dev = items(&devices)
            .find(|d| value(d, "UDID").is_some_and(|v| string(&v).eq_ignore_ascii_case(id)))
            .context("simulator not found")?;
        ensure!(
            value(&dev, "stateString").is_some_and(|v| string(&v) == "Booted"),
            "simulator not booted"
        );
        let model = value(&dev, "deviceType")
            .and_then(|d| value(&d, "identifier"))
            .context("missing device type")?;
        let name = string(&model);
        ensure!(
            name.starts_with("com.apple.CoreSimulator.SimDeviceType.iPhone-")
                && !name.contains("Duo"),
            "native driver requires a single-display iPhone"
        );
        Ok(dev)
    }
}
unsafe extern "C" {
    fn dispatch_get_global_queue(priority: isize, flags: usize) -> *mut AnyObject;
}
fn queue() -> *mut AnyObject {
    // SAFETY: dispatch owns the global default queue for the lifetime of the process.
    unsafe { dispatch_get_global_queue(0, 0) }
}

pub(super) fn run(id: &str, rx: mpsc::Receiver<Work>, ready: oneshot::Sender<Result<()>>) {
    let dev = match autoreleasepool(|_| device(id)) {
        Ok(d) => d,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    if ready.send(Ok(())).is_err() {
        return;
    }
    let mut client = None;
    for Work { op, reply, _turn } in rx {
        if reply.is_closed() {
            continue;
        }
        let result = autoreleasepool(|_| {
            if let Op::Ax(deadline, query) = op {
                return ax::snapshot(&dev, deadline, query, || reply.is_closed()).map(Some);
            }
            if client.is_none() {
                client = Some(hid::Client::open(&dev)?);
            }
            let hid = client.as_ref().unwrap();
            let outcome = match op {
                Op::Touch(from, to, ms) => hid.touch(from, to, ms),
                Op::Type(text) => hid.type_text(&text, || reply.is_closed()),
                Op::Ax(..) => unreachable!(),
            };
            if outcome.is_err() {
                client = None;
            }
            outcome?;
            Ok(None)
        });
        drop(_turn);
        let _ = reply.send(result);
    }
}
