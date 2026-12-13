use crate::lanes::{Action, Owner, Registry, web_action};
use anyhow::Result;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use tokio::{net::TcpListener, sync::watch};
use uuid::Uuid;

#[derive(Clone)]
struct App {
    reg: Registry,
    owner: Owner,
    token: String,
    host: String,
    view_only: bool,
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
                let mut status = app.reg.status(&app.owner)?;
                status["viewOnly"] = app.view_only.into();
                return Ok(Json(status).into_response());
            }
            Request::Screen { name, lease } => (name, lease, Action::Screenshot { output: None }),
            Request::Inspect { name, lease } => (name, lease, Action::Inspect),
            Request::Tap { name, lease, x, y } => (name, lease, Action::Tap { x, y }),
        };
        let mime = if matches!(action, Action::Screenshot { .. }) {
            "image/png"
        } else {
            "application/json"
        };
        let data = web_action(&app.reg, &app.owner, &name, &lease, action).await?;
        Ok((
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "no-store"),
            ],
            data,
        )
            .into_response())
    }
    .await;
    result.unwrap_or_else(|err| (StatusCode::CONFLICT, format!("{err:#}")).into_response())
}

async fn index() -> impl IntoResponse {
    const POLICY: &str = concat!(
        "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; ",
        "img-src blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'"
    );
    (
        [
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(include_str!("dashboard.html")),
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
        .route("/api", post(api))
        .with_state(App {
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
