use super::App;
use crate::lanes::{Action, web_action};
use anyhow::Result;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::hash::{DefaultHasher, Hasher};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum Request {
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

pub(super) async fn handle(
    State(app): State<App>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> Response {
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
