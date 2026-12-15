//! The notification queue is a single dirty bit. Read the latest display
//! surface on the encoder thread and never block SimulatorKit's callbacks.
use super::*;
use block2::RcBlock;
use bytes::Bytes;
use driver::video::{Frame, Publisher};
use objc2_foundation::NSSize;
use std::{ffi::c_void, ptr, time::Instant};
use tokio::sync::watch;

type Ref = *mut c_void;
#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    fn IOSurfaceGetWidth(surface: Ref) -> usize;
    fn IOSurfaceGetHeight(surface: Ref) -> usize;
    fn IOSurfaceGetID(surface: Ref) -> u32;
    fn IOSurfaceGetSeed(surface: Ref) -> u32;
}
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferCreateWithIOSurface(
        allocator: Ref,
        surface: Ref,
        attributes: Ref,
        out: *mut Ref,
    ) -> i32;
}
#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    fn VTCreateCGImageFromCVPixelBuffer(pixel: Ref, options: Ref, out: *mut Ref) -> i32;
}
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithData(data: Ref, kind: Ref, count: usize, options: Ref) -> Ref;
    fn CGImageDestinationAddImage(dest: Ref, image: Ref, properties: Ref);
    fn CGImageDestinationFinalize(dest: Ref) -> u8;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Ref);
}

struct Created(Ref);
impl Drop for Created {
    fn drop(&mut self) {
        // SAFETY: only non-null +1 Core Foundation objects are wrapped.
        unsafe { CFRelease(self.0) }
    }
}
fn jpeg(surface: &Obj) -> Result<Bytes> {
    let nil = ptr::null_mut();
    let mut pixel = nil;
    let mut image = nil;
    // SAFETY: retain the surface, buffer, image and mutable destination until
    // finalization. NSData bytes are copied before the pool drains.
    unsafe {
        let status = CVPixelBufferCreateWithIOSurface(
            nil,
            Retained::as_ptr(surface).cast_mut().cast(),
            nil,
            &mut pixel,
        );
        ensure!(
            status == 0 && !pixel.is_null(),
            "pixel buffer failed ({status})"
        );
        let pixel = Created(pixel);
        let status = VTCreateCGImageFromCVPixelBuffer(pixel.0, nil, &mut image);
        ensure!(
            status == 0 && !image.is_null(),
            "frame conversion failed ({status})"
        );
        let image = Created(image);
        let data: Obj = msg_send![class!(NSMutableData), data];
        let kind = NSString::from_str("public.jpeg");
        let dest = CGImageDestinationCreateWithData(
            Retained::as_ptr(&data).cast_mut().cast(),
            Retained::as_ptr(&kind).cast_mut().cast(),
            1,
            nil,
        );
        ensure!(!dest.is_null(), "JPEG destination unavailable");
        let dest = Created(dest);
        CGImageDestinationAddImage(dest.0, image.0, nil);
        ensure!(
            CGImageDestinationFinalize(dest.0) != 0,
            "JPEG encoding failed"
        );
        let len: usize = msg_send![&*data, length];
        let bytes: *const c_void = msg_send![&*data, bytes];
        ensure!(len > 0 && !bytes.is_null(), "empty JPEG");
        Ok(Bytes::copy_from_slice(std::slice::from_raw_parts(
            bytes.cast(),
            len,
        )))
    }
}

struct Display {
    descriptor: Obj,
    uuid: Obj,
}
impl Drop for Display {
    fn drop(&mut self) {
        // SAFETY: unregister once for each successful registration.
        unsafe {
            let unregister: unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) =
                std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
            unregister(
                &self.descriptor,
                sel!(unregisterScreenCallbacksWithUUID:),
                &self.uuid,
            );
        }
    }
}
// ROCK proxies forward selectors dynamically and do not implement KVC
// for their remote properties. These three getters return +0 objects.
fn property(object: &AnyObject, selector: Sel) -> Option<Obj> {
    require(object, selector).ok()?;
    unsafe { msg_send![object,performSelector:selector] }
}
fn attach(dev: &Obj, signal: mpsc::SyncSender<()>) -> Result<(Vec<Display>, NSSize)> {
    let model = value(dev, "deviceType").context("missing device type")?;
    require(&model, sel!(mainScreenSize))?;
    let size: NSSize = unsafe { msg_send![&*model, mainScreenSize] };
    let io = value(dev, "io").context("missing device IO")?;
    require(&io, sel!(updateIOPorts))?;
    unsafe {
        let _: () = msg_send![&*io, updateIOPorts];
    }
    let ports = value(&io, "deviceIOPorts").context("no IO ports")?;
    let mut displays = vec![];
    struct Signature;
    // SAFETY: ROCK needs the encoded void(void) signature with its implicit block pointer.
    unsafe impl block2::ManualBlockEncoding for Signature {
        type Arguments = ();
        type Return = ();
        const ENCODING_CSTR: &'static CStr = c"v8@?0";
    }
    let wake = RcBlock::with_encoding::<_, _, _, Signature>(move || {
        let _ = signal.try_send(());
    });
    for port in items(&ports) {
        if !property(&port, sel!(portIdentifier))
            .is_some_and(|p| string(&p) == "com.apple.framebuffer.display")
        {
            continue;
        }
        let Some(d) = property(&port, sel!(descriptor)) else {
            continue;
        };
        require(&d, sel!(framebufferSurface))?;
        require(&d, sel!(unregisterScreenCallbacksWithUUID:))?;
        require(
            &d,
            sel!(registerScreenCallbacksWithUUID:callbackQueue:frameCallback:surfacesChangedCallback:propertiesChangedCallback:),
        )?;
        // SAFETY: all three copied notification blocks have void(void) ABI.
        unsafe {
            let uuid: Obj = msg_send![class!(NSUUID), UUID];
            // The remote proxy forwards this method. There is no local
            // class entry for objc2's debug signature lookup.
            type Notify = block2::Block<dyn Fn()>;
            type Register = unsafe extern "C-unwind" fn(
                &AnyObject,
                Sel,
                &AnyObject,
                *mut AnyObject,
                &Notify,
                &Notify,
                &Notify,
            );
            let register: Register = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
            register(
                &d,
                sel!(registerScreenCallbacksWithUUID:callbackQueue:frameCallback:surfacesChangedCallback:propertiesChangedCallback:),
                &uuid,
                queue(),
                &wake,
                &wake,
                &wake,
            );
            displays.push(Display {
                descriptor: d,
                uuid,
            });
        }
    }
    ensure!(!displays.is_empty(), "no framebuffer ports");
    Ok((displays, size))
}

pub fn stream(id: &str, tx: &watch::Sender<Frame>) -> Result<()> {
    let (signal, events) = mpsc::sync_channel(1);
    let dev = autoreleasepool(|_| device(id))?;
    let (displays, size) = autoreleasepool(|_| attach(&dev, signal))?;
    let mut publisher = Publisher::default();
    let mut last = None;
    let mut cached = Bytes::new();
    let mut live = Instant::now();
    while !tx.is_closed() {
        let start = Instant::now();
        autoreleasepool(|_| -> Result<()> {
            for display in &displays {
                // SAFETY: framebufferSurface returns a borrowed IOSurface, toll-free
                // bridged to an ObjC object. property retains it for the encode.
                let Some(surface) = property(&display.descriptor, sel!(framebufferSurface)) else {
                    continue;
                };
                let raw = Retained::as_ptr(&surface).cast_mut().cast();
                let (w, h, stamp) = unsafe {
                    (
                        IOSurfaceGetWidth(raw),
                        IOSurfaceGetHeight(raw),
                        (IOSurfaceGetID(raw), IOSurfaceGetSeed(raw)),
                    )
                };
                // Ignore presentation overlays (including Xcode 27's 8K surface).
                if (w, h) != (size.width.round() as usize, size.height.round() as usize) {
                    continue;
                }
                live = Instant::now();
                if last != Some(stamp) {
                    cached = jpeg(&surface)?;
                    last = Some(stamp);
                }
                publisher.push(tx, cached.clone());
                break;
            }
            Ok(())
        })?;
        ensure!(
            live.elapsed() < Duration::from_secs(5),
            "no matching framebuffer"
        );
        let _ = events.recv_timeout(Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(33).saturating_sub(start.elapsed()));
    }
    autoreleasepool(|_| drop(displays));
    Ok(())
}
