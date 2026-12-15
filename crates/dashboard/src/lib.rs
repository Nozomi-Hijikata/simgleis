#![cfg(feature = "dashboard")]
mod api;
mod assets;
mod control;
mod live;
use anyhow::Result;
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use runtime::lanes::{Owner, Registry, Screens};
use serde::Deserialize;
use std::sync::Arc;
use tokio::{net::TcpListener, sync::watch};
use uuid::Uuid;

#[derive(Clone)]
struct App {
    updates: watch::Sender<serde_json::Value>,
    leases: watch::Sender<Vec<runtime::lanes::Entry>>,
    feeds: Arc<live::Feeds>,
    screens: Arc<Screens>,
    reg: Registry,
    owner: Owner,
    token: String,
    hosts: [String; 2],
    view_only: bool,
    abort: watch::Receiver<bool>,
}

impl App {
    fn authority(&self, headers: &HeaderMap) -> Option<&str> {
        let host = headers.get(header::HOST)?;
        self.hosts
            .iter()
            .map(String::as_str)
            .find(|candidate| host == *candidate)
    }

    fn local(&self, headers: &HeaderMap) -> bool {
        self.authority(headers).is_some_and(|host| {
            headers
                .get(header::ORIGIN)
                .is_some_and(|origin| origin == format!("http://{host}").as_str())
        })
    }
}
async fn index(
    State(app): State<App>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let host = app.authority(&headers).ok_or(StatusCode::FORBIDDEN)?;
    const POLICY: &str = concat!(
        "default-src 'none'; script-src 'self'; style-src 'self'; ",
        "img-src 'self' blob:; connect-src 'self' ws://HOST; frame-ancestors 'none'; base-uri 'none'"
    );
    Ok((
        [
            (
                header::CONTENT_SECURITY_POLICY,
                POLICY.replace("HOST", host),
            ),
            (header::REFERRER_POLICY, "no-referrer".to_owned()),
        ],
        Html(include_str!("dist/index.html")),
    ))
}

pub async fn serve(
    reg: Registry,
    owner: Owner,
    port: u16,
    view_only: bool,
    mut abort: watch::Receiver<bool>,
    ready: Option<tokio::sync::oneshot::Sender<(u16, String)>>,
) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let port = listener.local_addr()?.port();
    let hosts = ["localhost", "127.0.0.1"].map(|name| {
        if port == 80 {
            name.to_owned()
        } else {
            format!("{name}:{port}")
        }
    });
    let token = Uuid::new_v4().to_string();
    let url = format!("http://{}/#{token}", hosts[0]);
    let (leases, _) = watch::channel(Vec::new());
    let updates = control::monitor(reg.clone(), owner.clone(), abort.clone(), leases.clone());
    let router = Router::new()
        .route("/", get(index))
        .route(
            "/favicon.svg",
            get(async |headers: HeaderMap| assets::ICON.serve(&headers)),
        )
        .route(
            "/dashboard.css",
            get(async |headers: HeaderMap| assets::CSS.serve(&headers)),
        )
        .route(
            "/dashboard.js",
            get(async |headers: HeaderMap| assets::JS.serve(&headers)),
        )
        .route(
            "/licenses",
            get(async |headers: HeaderMap| assets::LICENSES.serve(&headers)),
        )
        .route("/api", post(api::handle))
        .route("/api/v1", post(api::handle))
        .route("/ws/v1/control", get(control::open))
        .route("/ws/v1/video/{lane}", get(live::open))
        .route("/live", get(live::open))
        .with_state(App {
            updates,
            leases,
            abort: abort.clone(),
            feeds: Arc::default(),
            screens: Arc::default(),
            reg,
            owner,
            token,
            hosts,
            view_only,
        });
    if let Some(tx) = ready {
        let _ = tx.send((port, url));
    } else {
        println!("{url}");
    }
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = abort.wait_for(|v| *v).await;
        })
        .await?;
    Ok(())
}
