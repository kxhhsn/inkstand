//! Installing the firmware of a screen from the control page.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::Refusal;
use super::api::screen_name;
use crate::app::App;
use crate::config::screen_id;
use crate::core::Standing;
use crate::firmware::{self, Published};
use crate::util::Fail;

type Shared = State<Arc<App>>;
type Answer = Result<Json<Value>, Refusal>;

/// Devices on the cable. The page asks again and again while it is open.
pub async fn overview(State(app): Shared) -> Json<Value> {
    Json(json!({"devices": firmware::list(), "file": app.firmware.file()}))
}

/// The published versions. Pages also learn by this what each screen can be
/// updated to.
pub async fn versions(State(app): Shared, Json(data): Json<Value>) -> Answer {
    let list = app.firmware.versions(&app.core.app().mirror, data["refresh"] == true).await?;
    Ok(Json(json!({"versions": list.iter().map(Published::row).collect::<Vec<_>>()})))
}

/// A firmware file picked in the browser, as the raw request body.
pub async fn file(State(app): Shared, body: Bytes) -> Answer {
    Ok(Json(app.firmware.accept(body.to_vec())?))
}

pub async fn flash(State(app): Shared, Json(data): Json<Value>) -> Answer {
    app.firmware.install(app.core.app().mirror, &data)?;
    Ok(Json(json!({"ok": true})))
}

/// Give a screen another firmware over the network.
pub async fn update(State(app): Shared, Json(data): Json<Value>) -> Answer {
    let text = |name: &str| data[name].as_str().unwrap_or("");
    let screen = app.core.firmwares().into_iter().find(|(id, _)| id == text("screen"));
    let screen = screen.ok_or_else(|| Fail::Input("这块屏幕还没有连接。".into()))?;
    app.firmware.update_screen(app.core.app().mirror, screen, text("version"))?;
    Ok(Json(json!({"ok": true})))
}

/// A piece of that firmware, for the screen it is meant for.
pub async fn program(
    State(app): Shared, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, RawQuery(query): RawQuery,
) -> Response {
    let screen = screen_name(&headers, peer);
    let from = query.as_deref().and_then(|query| query.strip_prefix("from=")).and_then(|from| from.parse().ok());
    let known = app.core.standing(&screen) == Standing::Added;
    match from.filter(|_| known).and_then(|from| app.firmware.piece(&screen, from)) {
        Some((piece, size)) => ([("x-firmware-size", size.to_string())], piece).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn wifi(State(app): Shared, Json(data): Json<Value>) -> Answer {
    let answer = app.firmware.wifi(&data).await?;
    // Whoever tells a screen on the cable to follow this computer wants it.
    if let Some(id) = answer["id"].as_str().filter(|id| screen_id(id))
        && app.lan_address().is_some_and(|own| data["server"] == own)
    {
        app.core.add_screen(id, None)?;
        app.expect(id);
    }
    Ok(Json(answer))
}
