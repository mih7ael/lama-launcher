//! WebView2 resource control. While LAMA is hidden in the tray (typically
//! while a game is running) the web view is made invisible, asked to keep its
//! memory low and suspended, so the UI costs next to nothing during play. It
//! resumes as soon as the window is shown again.

use tauri::{Emitter, WebviewWindow};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Profile2, ICoreWebView2_13, ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
};
use webview2_com::{ClearBrowsingDataCompletedHandler, TrySuspendCompletedHandler};
use windows::core::Interface;

pub const EVENT_WINDOW_SHOWN: &str = "window-shown";

pub fn set_active(window: &WebviewWindow, active: bool) {
    let res = window.with_webview(move |wv| unsafe {
        let controller = wv.controller();
        let Ok(core) = controller.CoreWebView2() else { return };
        if active {
            let _ = controller.SetIsVisible(true);
            if let Ok(c3) = core.cast::<ICoreWebView2_3>() {
                let _ = c3.Resume();
            }
            if let Ok(c19) = core.cast::<ICoreWebView2_19>() {
                let _ = c19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
            }
        } else {
            let _ = controller.SetIsVisible(false);
            if let Ok(c19) = core.cast::<ICoreWebView2_19>() {
                let _ = c19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
            if let Ok(c3) = core.cast::<ICoreWebView2_3>() {
                let handler = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                let _ = c3.TrySuspend(&handler);
            }
        }
    });
    if active && res.is_ok() {
        // Let the UI catch up on anything that happened while it was suspended.
        let _ = window.emit_to(window.label(), EVENT_WINDOW_SHOWN, ());
    }
}

/// Empty WebView2's disk cache. LAMA's pages and images are all local, so the
/// cache only duplicates files that are already on disk; clearing it at
/// startup keeps it from growing. Only the cache: nothing else is touched.
pub fn clear_disk_cache(window: &WebviewWindow) {
    let _ = window.with_webview(|wv| unsafe {
        let Ok(core) = wv.controller().CoreWebView2() else { return };
        let Ok(c13) = core.cast::<ICoreWebView2_13>() else { return };
        let Ok(profile) = c13.Profile().and_then(|p| p.cast::<ICoreWebView2Profile2>()) else { return };
        let handler = ClearBrowsingDataCompletedHandler::create(Box::new(|_| Ok(())));
        let _ = profile.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE, &handler);
    });
}
