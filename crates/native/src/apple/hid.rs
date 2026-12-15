//! SimulatorKit owns a message once sendWithMessage:freeWhenDone:... accepts it.
//! Never replay an input following a late or missing completion.
use super::*;
use block2::RcBlock;
use objc2::rc::Allocated;
use objc2_foundation::NSPoint;
use std::{ffi::c_void, ptr, thread};

type Mouse =
    unsafe extern "C" fn(*const NSPoint, *const NSPoint, u32, i32, f64, f64, u32) -> *mut c_void;
type Key = unsafe extern "C" fn(u32, u32) -> *mut c_void;
type HandOff = unsafe extern "C-unwind" fn(
    &AnyObject,
    Sel,
    *mut c_void,
    Bool,
    *mut AnyObject,
    &block2::Block<dyn Fn(*mut AnyObject)>,
);
pub(super) struct Client {
    obj: Obj,
    handoff: HandOff,
    mouse: Mouse,
    key: Key,
}
impl Client {
    pub(super) fn open(device: &AnyObject) -> Result<Self> {
        let class = class_named(c"_TtC12SimulatorKit24SimDeviceLegacyHIDClient")?;
        ensure!(
            class.instance_method(sel!(initWithDevice:error:)).is_some()
                && class
                    .instance_method(sel!(sendWithMessage:freeWhenDone:completionQueue:completion:))
                    .is_some(),
            "incompatible SimulatorKit HID client"
        );
        // SAFETY: these arm64 signatures are for the Indigo constructors in the
        // selected SimulatorKit. Both images remain loaded for the process lifetime.
        unsafe {
            let mouse = libc::dlsym(
                libc::RTLD_DEFAULT,
                c"IndigoHIDMessageForMouseNSEvent".as_ptr(),
            );
            let key = libc::dlsym(
                libc::RTLD_DEFAULT,
                c"IndigoHIDMessageForKeyboardArbitrary".as_ptr(),
            );
            ensure!(
                !mouse.is_null() && !key.is_null(),
                "missing SimulatorKit input functions"
            );
            let alloc: Allocated<AnyObject> = msg_send![class, alloc];
            let mut error = ptr::null_mut::<AnyObject>();
            let obj: Option<Obj> = msg_send![alloc,initWithDevice:device,error:&raw mut error];
            Ok(Self {
                // The first argument is an opaque IndigoHIDMessageStruct pointer.
                // Use the IMP directly so no Rust copy of its private layout is needed.
                handoff: std::mem::transmute::<objc2::runtime::Imp, HandOff>(
                    class
                        .instance_method(
                            sel!(sendWithMessage:freeWhenDone:completionQueue:completion:),
                        )
                        .unwrap()
                        .implementation(),
                ),
                obj: obj.context("SimulatorKit HID client unavailable")?,
                mouse: std::mem::transmute::<*mut c_void, Mouse>(mouse),
                key: std::mem::transmute::<*mut c_void, Key>(key),
            })
        }
    }
    fn send(&self, msg: *mut c_void) -> Result<()> {
        ensure!(!msg.is_null(), "could not construct HID message");
        let (tx, rx) = mpsc::sync_channel(1);
        let completion = RcBlock::new(move |error: *mut AnyObject| {
            let _ = tx.try_send(error.is_null());
        });
        // SAFETY: +1 Indigo allocation, released by SimulatorKit. The escaping
        // block only captures an owned sender, even if the operation times out.
        unsafe {
            (self.handoff)(
                &self.obj,
                sel!(sendWithMessage:freeWhenDone:completionQueue:completion:),
                msg,
                Bool::YES,
                queue(),
                &completion,
            );
        }
        ensure!(
            rx.recv_timeout(Duration::from_secs(2))
                .context("HID completion timed out")?,
            "SimulatorKit rejected input"
        );
        Ok(())
    }
    fn point(&self, p: [f64; 2], up: bool) -> Result<()> {
        let point = NSPoint::new(p[0], p[1]);
        // SAFETY: one normalized contact, integrated display, unit viewport.
        self.send(unsafe {
            (self.mouse)(&point, ptr::null(), 0x32, if up { 2 } else { 1 }, 1., 1., 0)
        })
    }
    pub(super) fn touch(&self, from: [f64; 2], to: Option<[f64; 2]>, ms: u64) -> Result<()> {
        let steps = if to.is_some() { 12 } else { 1 };
        let to = to.unwrap_or(from);
        self.point(from, false)?;
        for step in 1..=steps {
            thread::sleep(Duration::from_millis(ms));
            let pos =
                std::array::from_fn(|i| from[i] + (to[i] - from[i]) * step as f64 / steps as f64);
            if let Err(err) = self.point(pos, step == steps) {
                if step < steps {
                    let _ = self.point(pos, true);
                }
                return Err(err);
            }
        }
        Ok(())
    }
    pub(super) fn type_text(&self, text: &str, cancelled: impl Fn() -> bool) -> Result<()> {
        let key = |usage, dir| {
            // SAFETY: usages come from the bounded US key table, direction is down/up.
            let result = self.send(unsafe { (self.key)(usage, dir) });
            thread::sleep(Duration::from_millis(4));
            result
        };
        // JIS Eisu selects direct input on a Japanese simulator keyboard.
        key(0x91, 1)?;
        key(0x91, 2)?;
        thread::sleep(Duration::from_millis(60));
        for ch in text.bytes() {
            // Always finish releasing a key pair before observing cancellation.
            ensure!(!cancelled(), "typing interrupted");
            let (code, shift) = crate::keyboard::key(ch);
            if shift {
                key(225, 1)?
            }
            let down = key(code, 1);
            let up = key(code, 2);
            let release = if shift { key(225, 2) } else { Ok(()) };
            down.and(up).and(release)?;
        }
        thread::sleep(Duration::from_millis(50));
        Ok(())
    }
}
