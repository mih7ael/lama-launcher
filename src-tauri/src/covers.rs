//! Cover art for games that have no local artwork.
//!
//! Sources, in order:
//! 1. The platform's own catalog: Steam CDN (by app id), Epic (official image
//!    URL from the launcher's local catalog cache), GOG (public API).
//! 2. Steam store search, accepted only when the result name matches the game
//!    name exactly (after normalizing case, symbols and punctuation), so a
//!    similarly named game is never used.
//! 3. The game's own program icon, shown as an icon tile.
//!
//! Results are stored in `<data>/covers` and recorded per game, so each game
//! is looked up once; failed lookups are retried after a week. Everything runs
//! on one background thread, one request at a time.

use crate::error::AppResult;
use crate::models::{now_secs, Platform};
use crate::net;
use crate::state::{AppState, EVENT_GAME_UPDATED};
use crate::storage::games;
use rusqlite::params;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager};

const MAX_IMAGE: usize = 6 * 1024 * 1024;
const RETRY_AFTER_SECS: i64 = 7 * 24 * 3600;

static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn covers_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("covers")
}

struct Job {
    id: i64,
    name: String,
    platform: Platform,
    platform_id: Option<String>,
    exe: Option<String>,
    launch_uri: Option<String>,
}

/// Look up artwork for games that need it, in the background. `only` limits
/// the run to one game and ignores the retry delay (used by "Find cover art").
pub fn refresh(app: &AppHandle, only: Option<i64>) {
    let state = app.state::<AppState>();
    if only.is_none() && !state.settings().download_artwork {
        return;
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("covers".into()).spawn(move || {
        let _ = run(&app, only);
        RUNNING.store(false, Ordering::SeqCst);
    });
    if spawned.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

fn pending(app: &AppHandle, only: Option<i64>) -> AppResult<Vec<Job>> {
    let state = app.state::<AppState>();
    let cutoff = now_secs() - RETRY_AFTER_SECS;
    state.db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT id, name, platform, platform_id, exe_path, launch_uri FROM games
             WHERE custom_artwork IS NULL AND detected_artwork IS NULL
               AND (?1 IS NOT NULL AND id = ?1
                    OR ?1 IS NULL AND (fetched_artwork IS NULL OR fetched_artwork LIKE '%-icon.png')
                                  AND (artwork_checked_at IS NULL OR artwork_checked_at < ?2))",
        )?;
        let rows = stmt.query_map(params![only, cutoff], |r| {
            Ok(Job {
                id: r.get(0)?,
                name: r.get(1)?,
                platform: Platform::parse(&r.get::<_, String>(2)?),
                platform_id: r.get(3)?,
                exe: r.get(4)?,
                launch_uri: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    })
}

fn run(app: &AppHandle, only: Option<i64>) -> AppResult<()> {
    let jobs = pending(app, only)?;
    let mut epic: Option<HashMap<String, String>> = None;
    for job in jobs {
        let _ = process(app, &job, &mut epic);
    }
    Ok(())
}

/// What a lookup produced for one game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Found {
    Cover,
    Icon,
    Nothing,
}

/// Look up artwork for one game now (the "Find cover art" button), even if it
/// was checked recently. Runs on the caller's thread.
pub fn find_one(app: &AppHandle, id: i64) -> AppResult<Found> {
    let Some(job) = pending(app, Some(id))?.into_iter().next() else {
        // The game has its own artwork; nothing to look up.
        return Ok(Found::Nothing);
    };
    let mut epic = None;
    process(app, &job, &mut epic)
}

/// Serialises writes so a manual lookup and the background pass never replace
/// each other's files for the same game.
static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn process(app: &AppHandle, job: &Job, epic: &mut Option<HashMap<String, String>>) -> AppResult<Found> {
    let state = app.state::<AppState>();
    let dir = covers_dir(&state.data_dir);
    std::fs::create_dir_all(&dir)?;
    let (file, bytes, found) = match find_cover(job, epic) {
        Some((bytes, ext)) => (dir.join(format!("{}-{}.{ext}", job.id, now_secs())), bytes, Found::Cover),
        None => match program_icon(job).and_then(|p| exe_icon_png(&p)) {
            Some(png) => (dir.join(format!("{}-{}-icon.png", job.id, now_secs())), png, Found::Icon),
            None => {
                state.db.with(|c| {
                    c.execute("UPDATE games SET artwork_checked_at = ?1 WHERE id = ?2", params![now_secs(), job.id])?;
                    Ok(())
                })?;
                return Ok(Found::Nothing);
            }
        },
    };
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::write(&file, &bytes)?;
    let old: Option<String> = state
        .db
        .with(|c| Ok(c.query_row("SELECT fetched_artwork FROM games WHERE id = ?1", [job.id], |r| r.get(0))?))
        .unwrap_or(None);
    let saved = state.db.with(|c| {
        let n = c.execute(
            "UPDATE games SET fetched_artwork = ?1, artwork_checked_at = ?2 WHERE id = ?3",
            params![file.to_string_lossy(), now_secs(), job.id],
        )?;
        Ok(n > 0)
    });
    if !matches!(saved, Ok(true)) {
        let _ = std::fs::remove_file(&file);
        saved?;
        return Ok(Found::Nothing);
    }
    if let Some(old) = old.filter(|o| Path::new(o) != file) {
        delete_own(&state.data_dir, &old);
    }
    if let Ok(g) = state.db.with(|c| games::get(c, job.id)) {
        let _ = app.emit(EVENT_GAME_UPDATED, g);
    }
    Ok(found)
}

/// Delete a downloaded cover, but only files inside LAMA's covers folder.
pub fn delete_own(data_dir: &Path, path: &str) {
    let p = PathBuf::from(path);
    if crate::launch::process::is_inside(&p, &covers_dir(data_dir)) {
        let _ = std::fs::remove_file(p);
    }
}

fn find_cover(job: &Job, epic: &mut Option<HashMap<String, String>>) -> Option<(Vec<u8>, &'static str)> {
    let id = job.platform_id.as_deref().unwrap_or("");
    if job.platform == Platform::Steam && id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
        if let Some(img) = steam_cover(id) {
            return Some(img);
        }
    }
    let direct = match job.platform {
        Platform::Epic => {
            let catalog = epic.get_or_insert_with(epic_catalog);
            epic_item_id(job).and_then(|item| catalog.get(&item).cloned())
        }
        Platform::Gog if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() => gog_cover_url(id),
        _ => None,
    };
    if let Some(img) = direct.and_then(|u| download_image(&u)) {
        return Some(img);
    }
    // Roblox and Riot games are not sold on Steam; don't search for them.
    if matches!(job.platform, Platform::Roblox | Platform::Riot) {
        return None;
    }
    steam_search(&job.name).and_then(|app_id| steam_cover(&app_id))
}

/// Portrait cover of a Steam app. Older games have it at a fixed address;
/// newer ones (2025 on) only under a per-image folder that Steam's store
/// service names, so ask it when the fixed address has nothing.
fn steam_cover(app_id: &str) -> Option<(Vec<u8>, &'static str)> {
    let fixed = format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{app_id}/library_600x900.jpg");
    download_image(&fixed).or_else(|| steam_store_cover_url(app_id).and_then(|u| download_image(&u)))
}

fn steam_store_cover_url(app_id: &str) -> Option<String> {
    let query = format!(
        r#"{{"ids":[{{"appid":{app_id}}}],"context":{{"language":"english","country_code":"US"}},"data_request":{{"include_assets":true}}}}"#
    );
    let url = format!("https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}", net::encode(&query));
    let body = net::get(&url, 256 * 1024).ok()??;
    parse_store_cover(&body)
}

/// Cover address from an `IStoreBrowseService/GetItems` answer.
fn parse_store_cover(body: &[u8]) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let assets = v.get("response")?.get("store_items")?.get(0)?.get("assets")?;
    let file = assets.get("library_capsule")?.as_str()?;
    let format = assets.get("asset_url_format")?.as_str()?;
    if !format.contains("${FILENAME}") || file.contains("..") {
        return None;
    }
    Some(format!("https://shared.akamai.steamstatic.com/store_item_assets/{}", format.replace("${FILENAME}", file)))
}

/// Download and check that the result really is an image.
fn download_image(url: &str) -> Option<(Vec<u8>, &'static str)> {
    let bytes = net::get(url, MAX_IMAGE).ok()??;
    let ext = image_ext(&bytes)?;
    Some((bytes, ext))
}

fn image_ext(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Lowercase, drop trademark symbols and punctuation, collapse spaces.
pub fn normalize_title(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !matches!(c, '™' | '®' | '©'))
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Steam app id whose store name matches `name` exactly (normalized).
fn steam_search(name: &str) -> Option<String> {
    let wanted = normalize_title(name);
    if wanted.len() < 2 {
        return None;
    }
    let url = format!("https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US", net::encode(name));
    let body = net::get(&url, 512 * 1024).ok()??;
    // Stay well under Steam's request limits.
    std::thread::sleep(std::time::Duration::from_millis(400));
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    v.get("items")?.as_array()?.iter().find_map(|it| {
        let is_app = it.get("type").and_then(|t| t.as_str()) == Some("app");
        let matches = it.get("name").and_then(|n| n.as_str()).map(normalize_title).as_deref() == Some(wanted.as_str());
        (is_app && matches).then(|| it.get("id").and_then(|i| i.as_u64())).flatten().map(|i| i.to_string())
    })
}

fn gog_cover_url(id: &str) -> Option<String> {
    let body = net::get(&format!("https://api.gog.com/v2/games/{id}"), 2 * 1024 * 1024).ok()??;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let href = v.get("_links")?.get("boxArtImage")?.get("href")?.as_str()?;
    // GOG serves sized variants; this one is a 342x482 portrait cover.
    Some(match href.strip_suffix(".jpg") {
        Some(base) => format!("{base}_glx_vertical_cover.jpg"),
        None => href.to_string(),
    })
}

/// Epic catalog item id from the stored launch URI
/// (`com.epicgames.launcher://apps/<ns>%3A<item>%3A<app>?...`).
fn epic_item_id(job: &Job) -> Option<String> {
    let uri = job.launch_uri.as_deref()?;
    let rest = uri.split_once("://apps/")?.1;
    let rest = rest.split('?').next()?;
    let parts: Vec<&str> = rest.split("%3A").collect();
    (parts.len() == 3 && !parts[1].is_empty()).then(|| parts[1].to_string())
}

/// Map of Epic catalog item id -> portrait cover URL, read from the Epic
/// launcher's local catalog cache: the classic launcher's `catcache.bin`
/// (base64-encoded JSON list) and the new launcher's (December 2026)
/// `catalog-cache.json` (`{"items": {"<id>": {"item": {...}}}}`).
fn epic_catalog() -> HashMap<String, String> {
    let mut out = HashMap::new();
    let program_data = std::env::var_os("PROGRAMDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    if let Ok(raw) = std::fs::read(program_data.join(r"Epic\EpicGamesLauncher\Data\Catalog\catcache.bin")) {
        if let Some(items) = base64_decode(&raw).and_then(|j| serde_json::from_slice::<Vec<serde_json::Value>>(&j).ok()) {
            add_epic_covers(&mut out, items.iter());
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let file = PathBuf::from(local).join(r"com.epicgames.eglv2\cache\prod\catalog-cache.json");
        if let Ok(raw) = std::fs::read(file) {
            add_epic_covers(&mut out, epic_v2_items(&raw).iter());
        }
    }
    out
}

/// Catalog items from the new launcher's `catalog-cache.json`.
fn epic_v2_items(raw: &[u8]) -> Vec<serde_json::Value> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(raw) else { return Vec::new() };
    v.get("items")
        .and_then(|i| i.as_object())
        .map(|m| m.values().filter_map(|e| e.get("item").cloned()).collect())
        .unwrap_or_default()
}

fn add_epic_covers<'a>(out: &mut HashMap<String, String>, items: impl Iterator<Item = &'a serde_json::Value>) {
    for it in items {
        let Some(id) = it.get("id").and_then(|v| v.as_str()) else { continue };
        if out.contains_key(id) {
            continue;
        }
        let images = it.get("keyImages").and_then(|v| v.as_array());
        let url = images.and_then(|imgs| {
            ["DieselGameBoxTall", "OfferImageTall", "Thumbnail"].iter().find_map(|kind| {
                imgs.iter()
                    .find(|i| i.get("type").and_then(|t| t.as_str()) == Some(kind))
                    .and_then(|i| i.get("url").and_then(|u| u.as_str()))
            })
        });
        if let Some(u) = url.filter(|u| u.starts_with("https://")) {
            // Ask Epic's image service for a card-sized copy.
            let sep = if u.contains('?') { '&' } else { '?' };
            out.insert(id.to_string(), format!("{u}{sep}w=600&h=800&resize=1"));
        }
    }
}

fn base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in input {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Program whose icon represents the game.
/// The program that represents a game: its exe, the Roblox player, or the
/// most likely main exe in its install folder.
pub fn game_program(game: &crate::models::Game) -> Option<PathBuf> {
    if game.platform == Platform::Roblox {
        if let Some(p) = crate::detection::roblox::player_exe() {
            return Some(p);
        }
    }
    if let Some(p) = game.exe_path.as_deref().map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let dir = game.install_dir.as_deref().map(PathBuf::from).filter(|d| d.is_dir())?;
    crate::detection::exe_pick::pick_main_exe(&dir, &game.name)
}

fn program_icon(job: &Job) -> Option<PathBuf> {
    if job.platform == Platform::Roblox {
        if let Some(p) = crate::detection::roblox::player_exe() {
            return Some(p);
        }
    }
    job.exe.as_deref().map(PathBuf::from).filter(|p| p.is_file())
}

/// Extract the program's large icon (256 px where available) as PNG.
pub fn exe_icon_png(path: &Path) -> Option<Vec<u8>> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    const SIZE: i32 = 256;
    let wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut icon: HICON = std::ptr::null_mut();
        let mut icon_id: u32 = 0;
        let n = PrivateExtractIconsW(wide.as_ptr(), 0, SIZE, SIZE, &mut icon, &mut icon_id, 1, 0);
        if n == 0 || n == u32::MAX || icon.is_null() {
            return None;
        }
        let mut info: ICONINFO = std::mem::zeroed();
        let ok = GetIconInfo(icon, &mut info) != 0;
        let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
        let mut good = false;
        if ok && !info.hbmColor.is_null() {
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = SIZE;
            bmi.bmiHeader.biHeight = -SIZE; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            let dc = GetDC(std::ptr::null_mut());
            let lines = GetDIBits(dc, info.hbmColor, 0, SIZE as u32, pixels.as_mut_ptr() as *mut _, &mut bmi, DIB_RGB_COLORS);
            ReleaseDC(std::ptr::null_mut(), dc);
            good = lines == SIZE;
        }
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor as _);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask as _);
        }
        DestroyIcon(icon);
        if !good {
            return None;
        }
        // BGRA -> RGBA. Icons without an alpha channel are treated as opaque.
        let has_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        // Reject blank icons.
        if pixels.chunks_exact(4).all(|p| p[3] == 0) {
            return None;
        }
        crate::icons::encode_png(&pixels, SIZE as u32, SIZE as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_new_steam_cover_address() {
        let body = br#"{"response":{"store_items":[{"assets":{"asset_url_format":"steam/apps/4080220/${FILENAME}?t=1796407205","library_capsule":"81210d536b70c14e4cf9725f3f03d82bf64e5e25/library_capsule.jpg"}}]}}"#;
        assert_eq!(
            parse_store_cover(body).as_deref(),
            Some("https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/4080220/81210d536b70c14e4cf9725f3f03d82bf64e5e25/library_capsule.jpg?t=1796407205")
        );
        assert_eq!(parse_store_cover(br#"{"response":{"store_items":[{"assets":{}}]}}"#), None);
        assert_eq!(parse_store_cover(b"not json"), None);
    }

    #[test]
    #[ignore = "uses the internet"]
    fn finds_old_and_new_steam_covers() {
        assert!(steam_cover("730").is_some(), "Counter-Strike 2 (old address)");
        assert!(steam_cover("4080220").is_some(), "EA SPORTS FC 27 (new address)");
    }

    #[test]
    fn title_matching_is_exact_after_normalizing() {
        assert_eq!(normalize_title("Counter-Strike™ 2"), "counter strike 2");
        assert_eq!(normalize_title("DOOM: The Dark Ages"), "doom the dark ages");
        assert_ne!(normalize_title("Grand Theft Auto V"), normalize_title("Grand Theft Auto V Enhanced"));
    }

    #[test]
    fn epic_item_from_launch_uri() {
        let job = Job {
            id: 1,
            name: "Fortnite".into(),
            platform: Platform::Epic,
            platform_id: Some("Fortnite".into()),
            exe: None,
            launch_uri: Some("com.epicgames.launcher://apps/fn%3A4fe75bbc%3AFortnite?action=launch&silent=true".into()),
        };
        assert_eq!(epic_item_id(&job).as_deref(), Some("4fe75bbc"));
    }

    #[test]
    fn base64_and_image_detection() {
        assert_eq!(base64_decode(b"aGVsbG8=").unwrap(), b"hello");
        assert_eq!(image_ext(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(image_ext(b"<html>"), None);
    }

    #[test]
    fn extracts_a_program_icon() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let png = exe_icon_png(Path::new(&format!("{root}\\explorer.exe"))).expect("explorer has an icon");
        assert!(png.starts_with(b"\x89PNG"));
    }

    #[test]
    #[ignore = "network: looks up real artwork"]
    fn real_lookups() {
        let job = |platform, id: &str, name: &str, uri: Option<&str>| Job {
            id: 0,
            name: name.into(),
            platform,
            platform_id: Some(id.into()),
            exe: None,
            launch_uri: uri.map(str::to_string),
        };
        let mut epic = None;
        let fortnite = job(
            Platform::Epic,
            "Fortnite",
            "Fortnite",
            Some("com.epicgames.launcher://apps/fn%3A4fe75bbc5a674f4f9b356b5c90567da5%3AFortnite?action=launch&silent=true"),
        );
        let (bytes, ext) = find_cover(&fortnite, &mut epic).expect("Fortnite cover from the Epic catalog");
        println!("fortnite: {} bytes {ext}", bytes.len());
        assert_eq!(steam_search("Counter-Strike 2").as_deref(), Some("730"));
        assert!(steam_search("Some Game That Does Not Exist 98765").is_none());
        let gog = job(Platform::Gog, "1207658924", "Unreal Tournament 2004", None);
        println!("gog: {:?}", find_cover(&gog, &mut epic).map(|(b, e)| (b.len(), e)));
        let roblox = crate::detection::roblox::player_exe().expect("roblox installed");
        let png = exe_icon_png(&roblox).expect("roblox icon");
        std::fs::write(std::env::temp_dir().join("roblox-icon.png"), &png).unwrap();
        std::fs::write(std::env::temp_dir().join("fortnite-cover.jpg"), &bytes).unwrap();
    }

    #[test]
    fn reads_new_epic_catalog_cache() {
        let raw = br#"{"items":{"abc":{"item":{"id":"abc","title":"Fortnite","keyImages":[{"type":"Thumbnail","url":"https://x/t.jpg"},{"type":"DieselGameBoxTall","url":"https://x/tall.jpg"}]},"cachedAt":1}},"schemaVersion":1}"#;
        let items = epic_v2_items(raw);
        let mut out = HashMap::new();
        add_epic_covers(&mut out, items.iter());
        assert_eq!(out.get("abc").map(String::as_str), Some("https://x/tall.jpg?w=600&h=800&resize=1"));
        assert!(epic_v2_items(b"{oops").is_empty());
    }

    /// Prints the cover Epic's local cache has for Fortnite (run with --ignored).
    #[test]
    #[ignore]
    fn real_epic_catalog() {
        println!("fortnite cover: {:?}", epic_catalog().get("4fe75bbc5a674f4f9b356b5c90567da5"));
    }
}
