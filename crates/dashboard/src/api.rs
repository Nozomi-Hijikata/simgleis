use super::App;
use anyhow::Result;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use protocol::Request;
use runtime::lanes::{Action, web_action};
use std::hash::{DefaultHasher, Hasher};
pub(super) async fn handle(
    State(app): State<App>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> Response {
    if app.authority(&headers).is_none()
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
        let trace = matches!(req, Request::Trace { .. });
        let (name, lease, action) = match req {
            Request::Resources => {
                let output = tokio::process::Command::new("ps")
                    .args(["-p", &std::process::id().to_string(), "-o", "%cpu=,rss="])
                    .env("LC_ALL", "C")
                    .output()
                    .await?;
                let raw = std::str::from_utf8(&output.stdout)?;
                let mut values = raw.split_whitespace();
                let cpu = values.next().unwrap_or("").parse::<f64>()?;
                let rss = values.next().unwrap_or("").parse::<u64>()?;
                return Ok(Json(serde_json::json!({"cpu":cpu,"rssKiB":rss})).into_response());
            }
            Request::List => {
                let mut status = app.reg.status(&app.owner).await?;
                status["viewOnly"] = app.view_only.into();
                return Ok(Json(status).into_response());
            }
            Request::Create { name } => {
                app.reg.create_lane(&app.owner, &name).await?;
                return Ok(Json(serde_json::json!({})).into_response());
            }
            Request::Prune { name, lease } => {
                app.reg.prune_lane(&app.owner, &name, &lease).await?;
                return Ok(Json(serde_json::json!({})).into_response());
            }
            Request::Release { name, lease } => (name, lease, Action::Release { pool: false }),
            Request::Install { name, lease, app } => {
                (name, lease, Action::Install { app: app.into() })
            }
            Request::Stats { name, lease } | Request::Trace { name, lease } => {
                app.reg.check_lane(&app.owner, &name, &lease).await?;
                return Ok(Json(
                    app.reg
                        .history(
                            Some(&name),
                            100,
                            &Default::default(),
                            (!trace).then(Default::default),
                        )
                        .await?,
                )
                .into_response());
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
                    x: x.into(),
                    y: Some(y),
                    observe: false,
                    raw,
                    wait_for: None,
                    wait: false,
                    record: None,
                    changes: false,
                },
            ),
        };
        let data = app
            .reg
            .measure(
                &name,
                "dashboard",
                action.label(),
                web_action(&app.reg, &app.owner, &name, &lease, action, &app.screens),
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
