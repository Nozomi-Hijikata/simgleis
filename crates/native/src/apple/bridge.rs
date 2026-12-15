//! Translate synchronous AXP requests into CoreSimulator completion blocks.
//! AXPTranslator is process-global. Only a lookup holds the map lock, never an XPC.
use super::*;
use block2::RcBlock;
use objc2::runtime::ClassBuilder;
use objc2_foundation::NSRect;
use std::{
    collections::HashMap,
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

struct Transfer(Obj);
// SAFETY: only SimDevice (CoreSimulator service proxy) and retained immutable
// XPC responses cross queues. Mac accessibility elements never leave their worker.
unsafe impl Send for Transfer {}
struct Route {
    device: Transfer,
    requests: usize,
    failed: Arc<AtomicBool>,
    deadline: std::time::Instant,
}
static ACTIVE: LazyLock<Mutex<HashMap<String, Route>>> = LazyLock::new(Default::default);
static NEXT: AtomicU64 = AtomicU64::new(1);
type Raw = *mut AnyObject;

fn reply(token: &str, request: Raw) -> Option<Obj> {
    if request.is_null() {
        return None;
    }
    let (device, failed, deadline) = {
        let mut map = ACTIVE.lock().ok()?;
        let route = map.get_mut(token)?;
        route.requests += 1;
        (route.device.0.clone(), route.failed.clone(), route.deadline)
    };
    if failed.load(Ordering::Relaxed) {
        return None;
    }
    let limit = deadline
        .saturating_duration_since(std::time::Instant::now())
        .min(Duration::from_secs(5));
    if limit.is_zero() {
        failed.store(true, Ordering::Relaxed);
        return None;
    }
    let (tx, rx) = mpsc::sync_channel(1);
    let done = RcBlock::new(move |response: Raw| {
        // SAFETY: the XPC completion lends its argument for this callback.
        let _ = tx.try_send(unsafe { Retained::retain(response) }.map(Transfer));
    });
    // SAFETY: checked before registration. Completion is a copied ObjC block.
    unsafe {
        let _: () = msg_send![&*device,sendAccessibilityRequestAsync:request,completionQueue:queue(),completionHandler:&*done];
    }
    match rx.recv_timeout(limit) {
        Ok(Some(response)) => Some(response.0),
        _ => {
            failed.store(true, Ordering::Relaxed);
            None
        }
    }
}
extern "C-unwind" fn callback(_: &AnyObject, _: Sel, token: Raw) -> Raw {
    // SAFETY: AXP passes the NSString registered on the translation.
    let Some(token) = (unsafe { token.as_ref() }) else {
        return ptr::null_mut();
    };
    let token = string(token);
    let block = RcBlock::new(move |request: Raw| {
        if let Some(response) = reply(&token, request) {
            Retained::autorelease_return(response)
        } else if let Some(cls) = AnyClass::get(c"AXPTranslatorResponse") {
            unsafe { msg_send![cls, emptyResponse] }
        } else {
            ptr::null_mut()
        }
    });
    // SAFETY: copied blocks are ObjC objects on Darwin. The delegate method
    // has a +0 return convention; the translator can copy it for later use.
    let obj = unsafe { Retained::<AnyObject>::from_raw(RcBlock::into_raw(block).cast()) }.unwrap();
    Retained::autorelease_return(obj)
}
extern "C-unwind" fn frame(_: &AnyObject, _: Sel, rect: NSRect, _: Raw) -> NSRect {
    rect
}
extern "C-unwind" fn parent(_: &AnyObject, _: Sel, _: Raw) -> Raw {
    ptr::null_mut()
}

fn translator() -> Result<Obj> {
    let cls = class_named(c"AXPTranslator")?;
    let obj: Option<Obj> = unsafe { msg_send![cls, sharedInstance] };
    obj.context("AXPTranslator unavailable")
}
static SETUP: LazyLock<Result<(), String>> = LazyLock::new(|| init().map_err(|e| e.to_string()));
fn init() -> Result<()> {
    load(
        "/System/Library/PrivateFrameworks/AccessibilityPlatformTranslation.framework/AccessibilityPlatformTranslation",
    )?;
    let translator = translator()?;
    require(
        &translator,
        sel!(frontmostApplicationWithDisplayId:bridgeDelegateToken:),
    )?;
    require(&translator, sel!(macPlatformElementFromTranslation:))?;
    require(
        &translator,
        sel!(objectAtPoint:displayId:bridgeDelegateToken:),
    )?;
    require(&translator, sel!(setBridgeTokenDelegate:))?;
    require(&translator, sel!(setSupportsDelegateTokens:))?;
    require(&translator, sel!(setAccessibilityEnabled:))?;
    let mut builder = ClassBuilder::new(c"SimgleisAXDelegate", class!(NSObject))
        .context("duplicate AX bridge")?;
    // SAFETY: these three signatures implement AXPTranslationTokenDelegateHelper.
    // The singleton translator keeps a weak delegate, so pin one for its lifetime.
    unsafe {
        builder.add_method(
            sel!(accessibilityTranslationDelegateBridgeCallbackWithToken:),
            callback as extern "C-unwind" fn(_, _, _) -> _,
        );
        builder.add_method(
            sel!(accessibilityTranslationConvertPlatformFrameToSystem:withToken:),
            frame as extern "C-unwind" fn(_, _, _, _) -> _,
        );
        builder.add_method(
            sel!(accessibilityTranslationRootParentWithToken:),
            parent as extern "C-unwind" fn(_, _, _) -> _,
        );
        let delegate: Obj = msg_send![builder.register(), new];
        let _: () = msg_send![&*translator,setBridgeTokenDelegate:&*delegate];
        std::mem::forget(delegate);
        let _: () = msg_send![&*translator,setSupportsDelegateTokens:Bool::YES];
        let _: () = msg_send![&*translator,setAccessibilityEnabled:Bool::YES];
    }
    Ok(())
}
pub(super) struct Bridge {
    pub translator: Obj,
    pub token: Retained<NSString>,
    key: String,
    failed: Arc<AtomicBool>,
}
impl Bridge {
    // Hold the route lock only to sample this walk's own request count.
    pub fn requests(&self) -> usize {
        ACTIVE.lock().unwrap()[&self.key].requests
    }
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }
    pub fn new(device: &Obj, deadline: std::time::Instant) -> Result<Self> {
        SETUP.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
        require(
            device,
            sel!(sendAccessibilityRequestAsync:completionQueue:completionHandler:),
        )?;
        let translator = translator()?;
        let key = format!("sg-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let token = NSString::from_str(&key);
        let failed = Arc::default();
        ACTIVE.lock().unwrap().insert(
            key.clone(),
            Route {
                device: Transfer(device.clone()),
                requests: 0,
                deadline,
                failed: Arc::clone(&failed),
            },
        );
        Ok(Self {
            translator,
            token,
            key,
            failed,
        })
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap().remove(&self.key);
    }
}
