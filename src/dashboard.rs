mod live;
use crate::lanes::{Action, Owner, Registry, Screens, web_action};
use anyhow::Result;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use std::{
    hash::{DefaultHasher, Hasher},
    sync::Arc,
};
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

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    List,
    Screen {
        name: String,
        lease: String,
    },
    Inspect {
        name: String,
        lease: String,
    },
    Tap {
        name: String,
        lease: String,
        x: f64,
        y: f64,
        #[serde(default)]
        raw: bool,
    },
}

async fn api(State(app): State<App>, headers: HeaderMap, Json(req): Json<Request>) -> Response {
    if headers
        .get(header::HOST)
        .is_none_or(|v| v != app.host.as_str())
        || headers
            .get("x-simgleis")
            .is_none_or(|v| v != app.token.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if app.view_only && !matches!(req, Request::List | Request::Screen { .. }) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let result: Result<Response> = async {
        let (name, lease, action) = match req {
            Request::List => {
                let mut status = app.reg.status(&app.owner).await?;
                status["viewOnly"] = app.view_only.into();
                return Ok(Json(status).into_response());
            }
            Request::Screen { name, lease } => {
                let data = app
                    .reg
                    .measure(
                        &name,
                        "dashboard",
                        Some("screenshot"),
                        app.screens.read(&app.reg, &app.owner, &name, &lease),
                    )
                    .await?;
                // A freshness hint only. Always authorize and capture before comparing.
                let mut digest = DefaultHasher::new();
                digest.write(lease.as_bytes());
                digest.write(&data);
                let tag = format!("{:016x}", digest.finish());
                if headers
                    .get("x-simgleis-frame")
                    .is_some_and(|v| v == tag.as_str())
                {
                    return Ok(StatusCode::NO_CONTENT.into_response());
                }
                return Ok((
                    [
                        (header::CONTENT_TYPE, "image/png"),
                        (header::CACHE_CONTROL, "no-store"),
                        (
                            header::HeaderName::from_static("x-simgleis-frame"),
                            tag.as_str(),
                        ),
                    ],
                    data,
                )
                    .into_response());
            }
            Request::Inspect { name, lease } => (name, lease, Action::Inspect { id: None }),
            Request::Tap {
                name,
                lease,
                x,
                y,
                raw,
            } => (
                name,
                lease,
                Action::Tap {
                    x,
                    y,
                    raw,
                    wait_for: None,
                },
            ),
        };
        let data = app
            .reg
            .measure(
                &name,
                "dashboard",
                action.label(),
                web_action(&app.reg, &app.owner, &name, &lease, action),
            )
            .await?;
        Ok((
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            data,
        )
            .into_response())
    }
    .await;
    result.unwrap_or_else(|err| (StatusCode::CONFLICT, format!("{err:#}")).into_response())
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
        Html(include_str!("dashboard/index.html")),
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
            get(async || {
                asset(
                    "text/css; charset=utf-8",
                    include_str!("dashboard/dashboard.css"),
                )
            }),
        )
        .route(
            "/dashboard.js",
            get(async || {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("dashboard/dashboard.js"),
                )
            }),
        )
        .route(
            "/live.js",
            get(async || {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("dashboard/live.js"),
                )
            }),
        )
        .route("/api", post(api))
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
