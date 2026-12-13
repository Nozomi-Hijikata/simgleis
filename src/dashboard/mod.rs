mod api;
mod live;
use crate::lanes::{Owner, Registry, Screens};
use anyhow::Result;
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use std::sync::Arc;
use tokio::{net::TcpListener, sync::watch};
use uuid::Uuid;

#[derive(Clone)]
struct App {
    feeds: Arc<live::Feeds>,
    screens: Arc<Screens>,
    reg: Registry,
    owner: Owner,
    token: String,
    host: String,
    view_only: bool,
    abort: watch::Receiver<bool>,
}

async fn index(State(app): State<App>) -> impl IntoResponse {
    const POLICY: &str = concat!(
        "default-src 'none'; script-src 'self'; style-src 'self'; ",
        "img-src blob:; connect-src 'self' ws://HOST; frame-ancestors 'none'; base-uri 'none'"
    );
    (
        [
            (
                header::CONTENT_SECURITY_POLICY,
                POLICY.replace("HOST", &app.host),
            ),
            (header::REFERRER_POLICY, "no-referrer".to_owned()),
        ],
        Html(include_str!("web/index.html")),
    )
}

fn asset(mime: &'static str, content: &'static str) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        content,
    )
}

pub async fn serve(
    reg: Registry,
    owner: Owner,
    port: u16,
    view_only: bool,
    mut abort: watch::Receiver<bool>,
) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let host = listener.local_addr()?.to_string();
    let token = Uuid::new_v4().to_string();
    let url = format!("http://{host}/#{token}");
    let router = Router::new()
        .route("/", get(index))
        .route(
            "/dashboard.css",
            get(async || asset("text/css; charset=utf-8", include_str!("web/dashboard.css"))),
        )
        .route(
            "/dashboard.js",
            get(async || {
                asset(
                    "text/javascript; charset=utf-8",
                    concat!(
                        include_str!("web/common.js"),
                        "\n",
                        include_str!("web/grid.js"),
                        "\n",
                        include_str!("web/detail.js"),
                        "\n",
                        include_str!("web/app.js")
                    ),
                )
            }),
        )
        .route(
            "/live.js",
            get(async || {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("web/live.js"),
                )
            }),
        )
        .route("/api", post(api::handle))
        .route("/live", get(live::open))
        .with_state(App {
            abort: abort.clone(),
            feeds: Arc::default(),
            screens: Arc::new(Screens::new()),
            reg,
            owner,
            token,
            host,
            view_only,
        });
    println!("{url}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = abort.wait_for(|v| *v).await;
        })
        .await?;
    Ok(())
}
