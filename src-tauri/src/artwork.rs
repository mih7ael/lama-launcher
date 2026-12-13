//! Game artwork. Images are served to the UI through the `lama://` protocol
//! (`http://lama.localhost/artwork/<game id>` on Windows), which only serves
//! the artwork file recorded for that game - the frontend gets no general
//! file system access.

use crate::error::{AppError, AppResult};
use crate::models::now_millis;
use crate::state::AppState;
use crate::storage::games;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager};

const MAX_IMAGE_BYTES: u64 = 15 * 1024 * 1024;
const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp"];

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        _ => "application/octet-stream",
    }
}

fn not_found() -> Response<Vec<u8>> {
    Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()).expect("static response")
}

/// Handle `lama://artwork/<id>` and `lama://icon/<id>` requests.
pub fn serve(app: &AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let path = request.uri().path();
    if let Some(id) = path.strip_prefix("/icon/").and_then(|s| s.parse::<i64>().ok()) {
        return serve_program_icon(app, id);
    }
    let Some(id) = path.strip_prefix("/artwork/").and_then(|s| s.parse::<i64>().ok()) else {
        return not_found();
    };
    let state = app.state::<AppState>();
    let Ok(Some(file)) = state.db.with(|c| games::artwork_path(c, id)) else { return not_found() };
    let file = PathBuf::from(file);
    match std::fs::read(&file) {
        Ok(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, mime(&file))
            // The file is already on disk: don't let WebView2 store a second copy.
            .header(header::CACHE_CONTROL, "no-store")
            .body(bytes)
            .unwrap_or_else(|_| not_found()),
        Err(_) => not_found(),
    }
}

/// Program icons extracted this session, keyed by game id and program path
/// (a few KB each; a changed program path extracts again).
static PROGRAM_ICONS: Mutex<Option<HashMap<(i64, PathBuf), Option<Arc<Vec<u8>>>>>> = Mutex::new(None);

/// The game's own program icon (used by the list view).
fn serve_program_icon(app: &AppHandle, id: i64) -> Response<Vec<u8>> {
    let state = app.state::<AppState>();
    let Ok(game) = state.db.with(|c| games::get(c, id)) else { return not_found() };
    let Some(exe) = crate::covers::game_program(&game) else { return not_found() };
    let key = (id, exe.clone());
    let cached = PROGRAM_ICONS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get(&key).cloned();
    let png = match cached {
        Some(v) => v,
        None => {
            let v = crate::covers::exe_icon_png(&exe).map(Arc::new);
            PROGRAM_ICONS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, v.clone());
            v
        }
    };
    match png {
        Some(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(bytes.as_ref().clone())
            .unwrap_or_else(|_| not_found()),
        None => not_found(),
    }
}

pub fn artwork_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("artwork")
}

/// Copy a user-chosen image into LAMA's data folder.
pub fn import_image(data_dir: &Path, game_id: i64, source: &str) -> AppResult<PathBuf> {
    let src = PathBuf::from(source.trim());
    let ext = src.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default();
    if !src.is_absolute() || !EXTENSIONS.contains(&ext.as_str()) {
        return Err(AppError::new(tr!("Please choose a PNG, JPG, WEBP, GIF or BMP image.")));
    }
    let meta = std::fs::metadata(&src).map_err(|_| AppError::new(tr!("The image file was not found.")))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(AppError::new(tr!("The image file is empty or not a file.")));
    }
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(AppError::new(tr!("The image is larger than 15 MB.")));
    }
    let dir = artwork_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(format!("{game_id}-{}.{ext}", now_millis()));
    std::fs::copy(&src, &target)?;
    Ok(target)
}

/// Delete an artwork file, but only if LAMA created it.
pub fn delete_own(data_dir: &Path, path: Option<&str>) {
    if let Some(p) = path {
        let p = PathBuf::from(p);
        if crate::launch::process::is_inside(&p, &artwork_dir(data_dir)) {
            let _ = std::fs::remove_file(p);
        }
    }
}
