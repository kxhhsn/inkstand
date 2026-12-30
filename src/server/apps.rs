//! Requests about applications: installing, settings, files and their pages.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use super::{Refusal, bytes};
use crate::app::App;
use crate::util::Fail;

type Shared = State<Arc<App>>;
type Answer = Result<Json<Value>, Refusal>;

/// Largest application, and largest file that is given to one.
pub const LARGEST: usize = 64 * 1024 * 1024;

/// A page of an application may do nothing but draw and talk to the page around
/// it. In particular it reaches no other computer.
const POLICY: &str = "sandbox allow-scripts allow-downloads; default-src 'none'; script-src 'unsafe-inline' blob:; \
    style-src 'unsafe-inline'; img-src data: blob:; media-src data: blob:; font-src data:; worker-src blob:; \
    frame-ancestors 'self'";
const BRIDGE: &str = include_str!("bridge.js");

fn done() -> Answer {
    Ok(Json(json!({"ok": true})))
}

pub async fn details(State(app): Shared, Path(id): Path<String>) -> Answer {
    Ok(Json(app.core.app_details(&id)?))
}

/// The icon. Its address changes with the version, so a browser may keep it.
pub async fn icon(State(app): Shared, Path(id): Path<String>) -> Response {
    let Some((kind, data)) = app.core.apps.icon_file(&id) else { return StatusCode::NOT_FOUND.into_response() };
    let mut response = bytes(kind, data);
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    // Whoever opens it as a page must not run what may be in it.
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
    response
}

pub async fn page(State(app): Shared, Path(id): Path<String>) -> Response {
    let installed = app.core.apps.find(&id);
    let name = installed.as_ref().and_then(|app| app.manifest.page.as_deref());
    let Some(page) = name.and_then(|name| app.core.apps.page_file(&id, name)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let page = String::from_utf8_lossy(&page);
    let mut response = bytes("text/html; charset=utf-8", format!("<!doctype html><script>{BRIDGE}</script>{page}"));
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    response
}

/// Install an application from a file.
pub async fn install(State(app): Shared, data: Bytes) -> Answer {
    Ok(Json(json!({"id": app.core.install_app(&data)?})))
}

pub async fn change(State(app): Shared, Json(data): Json<Value>) -> Answer {
    let text = |name: &str| data[name].as_str().unwrap_or("");
    let (core, id) = (&app.core, text("id"));
    match text("operation") {
        "install" => {
            let mirror = core.app().mirror;
            let file = core.store.fetch(&core.http, &mirror, id).await?;
            return Ok(Json(json!({"id": core.install_app(&file)?})));
        }
        "remove" => core.remove_app(id, data["everything"] == true)?,
        "restart" => core.apps.restart(id),
        "settings" => {
            let empty = Map::new();
            core.apps.change_settings(id, data["values"].as_object().unwrap_or(&empty))?;
        }
        "delete_file" => core.apps.delete_upload(id, text("name"))?,
        _ => return Err(Fail::Input("不支持此操作。".into()).into()),
    }
    done()
}

/// The applications that can be installed.
pub async fn store(State(app): Shared, RawQuery(query): RawQuery) -> Answer {
    let core = &app.core;
    let again = query.is_some_and(|query| query == "again");
    let list = core.store.list(&core.http, &core.app().mirror, again).await?;
    let row = |offer: &crate::apps::store::Offer| {
        let present = core.apps.find(&offer.id);
        offer.row(present.as_ref().map(|app| &app.manifest))
    };
    Ok(Json(json!({"apps": list.iter().map(row).collect::<Vec<_>>()})))
}

pub async fn upload(State(app): Shared, Path((id, name)): Path<(String, String)>, data: Bytes) -> Answer {
    app.core.apps.upload(&id, &name, &data)?;
    done()
}

pub async fn file(State(app): Shared, Path((id, name)): Path<(String, String)>) -> Response {
    let Some(data) = app.core.apps.uploaded(&id, &name) else { return StatusCode::NOT_FOUND.into_response() };
    let mut response = bytes("application/octet-stream", data);
    response.headers_mut().insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    response
}
