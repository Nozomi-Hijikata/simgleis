//! Swift is loaded once per process. See include/simgleis.h for the ownership contract.
//! Rust pointers never escape into an asynchronous callback. Late replies use their
//! original token, and the device stays locked until Swift actually finishes.
use anyhow::{Context, Result, ensure};
use driver::video::{Frame, Publisher};
use serde_json::Value;
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char},
    fs::File,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{oneshot, watch};

type Reply = extern "C" fn(u64, i32, *const u8, usize);
type OpenFn = unsafe extern "C" fn(*const c_char) -> usize;
type CloseFn = unsafe extern "C" fn(usize);
type RequestFn =
    unsafe extern "C" fn(usize, u64, i32, f64, f64, f64, f64, u32, *const u8, usize, Reply);
type StartFn = unsafe extern "C" fn(usize, u64, Reply) -> usize;
type StopFn = unsafe extern "C" fn(usize);
struct Api {
    open: OpenFn,
    close: CloseFn,
    request: RequestFn,
    start: StartFn,
    stop: StopFn,
}

impl Api {
    fn load(path: &Path) -> Result<Self> {
        ensure!(path.is_absolute(), "SIMGLEIS_NATIVE_LIB must be absolute");
        let name = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: Only load an explicitly selected, trusted library. Pin the image
        // for process lifetime, including when Swift has asynchronous teardown work.
        let lib = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        ensure!(
            !lib.is_null(),
            "cannot load native library {}. Check architecture, dependencies and signing",
            path.display()
        );
        let symbol = |name: &CStr| -> Result<*mut libc::c_void> {
            // SAFETY: lib is live, name is NUL terminated.
            let ptr = unsafe { libc::dlsym(lib, name.as_ptr()) };
            ensure!(!ptr.is_null(), "missing native symbol {name:?}");
            Ok(ptr)
        };
        // SAFETY: exact signatures from simgleis.h. Verify ABI before any other calls.
        unsafe {
            let version = std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn() -> u32>(
                symbol(c"sg_version")?,
            );
            ensure!(version() == 1, "unsupported native ABI version");
            Ok(Self {
                open: std::mem::transmute::<*mut libc::c_void, OpenFn>(symbol(c"sg_open")?),
                close: std::mem::transmute::<*mut libc::c_void, CloseFn>(symbol(c"sg_close")?),
                request: std::mem::transmute::<*mut libc::c_void, RequestFn>(symbol(
                    c"sg_request",
                )?),
                start: std::mem::transmute::<*mut libc::c_void, StartFn>(symbol(
                    c"sg_video_start",
                )?),
                stop: std::mem::transmute::<*mut libc::c_void, StopFn>(symbol(c"sg_video_stop")?),
            })
        }
    }
}

fn api() -> Result<&'static Api> {
    static LIB: OnceLock<Result<Api, String>> = OnceLock::new();
    LIB.get_or_init(|| {
        let path = std::env::var_os("SIMGLEIS_NATIVE_LIB")
            .map(PathBuf::from)
            .context(
                "set SIMGLEIS_NATIVE_LIB to the absolute path printed by scripts/build-native.sh",
            );
        path.and_then(|p| Api::load(&p)).map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|s| anyhow::anyhow!("{s}"))
}
pub fn check() -> Result<()> {
    api().map(|_| ())
}

static NEXT: AtomicU64 = AtomicU64::new(1);
fn token() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}
struct Handle {
    api: &'static Api,
    raw: usize,
    busy: AtomicBool,
    _lease: Option<Arc<File>>,
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: last reference, including outstanding requests and subscriptions.
        unsafe { (self.api.close)(self.raw) }
    }
}
struct Pending {
    device: Arc<Handle>,
    ax: bool,
    reply: oneshot::Sender<Result<Value>>,
}
static CALLS: LazyLock<Mutex<HashMap<u64, Pending>>> = LazyLock::new(Default::default);

extern "C" fn complete(key: u64, status: i32, ptr: *const u8, len: usize) {
    let Some(p) = CALLS.lock().unwrap().remove(&key) else {
        return;
    };
    p.device.busy.store(false, Ordering::Release);
    if p.reply.is_closed() {
        return;
    }
    let result = (|| {
        ensure!(status == 0, "Swift driver rejected operation ({status})");
        if !p.ax {
            ensure!(len == 0, "unexpected input response");
            return Ok(Value::Null);
        }
        ensure!(
            !ptr.is_null() && (1..=8 * 1024 * 1024).contains(&len),
            "invalid native AX size"
        );
        // SAFETY: Swift loans these bytes through this call only. Parse directly.
        let data = unsafe { std::slice::from_raw_parts(ptr, len) };
        let roots: Value = serde_json::from_slice(data)?;
        ensure!(roots.is_array(), "invalid native AX roots");
        Ok(roots)
    })();
    let _ = p.reply.send(result);
}

pub struct Client(Arc<Handle>);
impl Client {
    pub async fn open(id: &str, lease: Option<Arc<File>>) -> Result<Self> {
        let id = CString::new(id)?;
        tokio::time::timeout(
            super::START,
            tokio::task::spawn_blocking(move || {
                let api = api()?;
                // SAFETY: the borrowed device ID remains valid through open.
                let raw = unsafe { (api.open)(id.as_ptr()) };
                ensure!(raw != 0, "native device not ready or unsupported");
                Ok(Self(Arc::new(Handle {
                    api,
                    raw,
                    busy: AtomicBool::new(false),
                    _lease: lease,
                })))
            }),
        )
        .await
        .context("native open timed out")??
    }
    async fn send(
        &self,
        op: i32,
        from: [f64; 2],
        to: [f64; 2],
        delay: u32,
        text: &[u8],
        limit: Duration,
    ) -> Result<Value> {
        let d = &self.0;
        ensure!(
            !d.busy.swap(true, Ordering::AcqRel),
            "native operation still in flight. Inspect before retrying"
        );
        let key = token();
        let (tx, rx) = oneshot::channel();
        CALLS.lock().unwrap().insert(
            key,
            Pending {
                device: d.clone(),
                ax: op == 1,
                reply: tx,
            },
        );
        // SAFETY: Swift copies the text before returning. The pending entry keeps
        // the handle and file lock alive even if the caller abandons this future.
        unsafe {
            (d.api.request)(
                d.raw,
                key,
                op,
                from[0],
                from[1],
                to[0],
                to[1],
                delay,
                text.as_ptr(),
                text.len(),
                complete,
            )
        }
        tokio::time::timeout(limit, rx)
            .await
            .context("native operation timed out. Inspect before retrying")??
    }
    pub async fn snapshot(&self, limit: Duration) -> Result<Value> {
        self.send(1, [0.; 2], [0.; 2], 0, &[], limit).await
    }
    pub async fn touch(&self, from: [f64; 2], to: Option<[f64; 2]>, hold: u64) -> Result<()> {
        super::validate_touch(from, to, hold)?;
        self.send(
            if to.is_some() { 3 } else { 2 },
            from,
            to.unwrap_or(from),
            hold as u32,
            &[],
            Duration::from_secs(5),
        )
        .await
        .context("native input unconfirmed. Inspect before retrying")?;
        Ok(())
    }
    pub async fn type_text(&self, text: &str) -> Result<()> {
        super::validate_text(text)?;
        self.send(
            4,
            [0.; 2],
            [0.; 2],
            0,
            text.as_bytes(),
            Duration::from_secs(30),
        )
        .await
        .context("native input unconfirmed. Inspect before retrying")?;
        Ok(())
    }
    pub fn subscribe(&self, feed: &driver::video::Feed) -> watch::Receiver<Frame> {
        let device = self.0.clone();
        feed.subscribe(move |tx| async move {
            let key = token();
            let (done, rx) = oneshot::channel();
            STREAMS.lock().unwrap().insert(
                key,
                Arc::new(Stream {
                    tx,
                    publisher: Default::default(),
                    _done: done,
                }),
            );
            // SAFETY: callbacks carry a token only, never a borrowed Rust address.
            let raw = unsafe { (device.api.start)(device.raw, key, frame) };
            let _subscription = Subscription { device, key, raw };
            ensure!(raw != 0, "video unavailable");
            let _ = rx.await;
            Ok(())
        })
    }
}

struct Stream {
    tx: Arc<watch::Sender<Frame>>,
    publisher: Mutex<Publisher>,
    _done: oneshot::Sender<()>,
}
static STREAMS: LazyLock<Mutex<HashMap<u64, Arc<Stream>>>> = LazyLock::new(Default::default);
extern "C" fn frame(key: u64, status: i32, ptr: *const u8, len: usize) {
    let Some(stream) = STREAMS.lock().unwrap().get(&key).cloned() else {
        return;
    };
    if status != 0 || ptr.is_null() || !(4..=12 * 1024 * 1024).contains(&len) {
        STREAMS.lock().unwrap().remove(&key);
        return;
    }
    // SAFETY: the JPEG is borrowed from Swift until the callback returns.
    let data = unsafe { std::slice::from_raw_parts(ptr, len) };
    if !data.starts_with(&[255, 216]) || !data.ends_with(&[255, 217]) {
        STREAMS.lock().unwrap().remove(&key);
        return;
    }
    stream
        .publisher
        .lock()
        .unwrap()
        .push_borrowed(&stream.tx, data);
}
struct Subscription {
    device: Arc<Handle>,
    key: u64,
    raw: usize,
}
impl Drop for Subscription {
    fn drop(&mut self) {
        STREAMS.lock().unwrap().remove(&self.key);
        if self.raw != 0 {
            // SAFETY: stop exactly once. No map lock is held across foreign code.
            unsafe { (self.device.api.stop)(self.raw) }
        }
    }
}
