//! Embedded monochrome SVG icons for the unified player control bar.
//! Registered via `Application::new().with_assets(EmbeddedAssets)` so GPUI `svg()`
//! can tint every icon dynamically with `.text_color(...)` (zero external files, zero emoji).

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct EmbeddedAssets;

const PLAY_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M7.5 5.25c0-1.15 1.25-1.86 2.24-1.27l10.2 6.08c.96.57.96 1.97 0 2.54l-10.2 6.08c-.99.59-2.24-.12-2.24-1.27V5.25z"/></svg>"#;

const PAUSE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4.5" width="4.2" height="15" rx="1.4"/><rect x="13.8" y="4.5" width="4.2" height="15" rx="1.4"/></svg>"#;

const NEXT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="5,5.5 14.5,12 5,18.5" fill="currentColor" stroke="none"/><line x1="18.5" y1="5.5" x2="18.5" y2="18.5"/></svg>"#;

const DANMAKU_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4.5" width="18" height="14" rx="3"/><line x1="7" y1="9.5" x2="12.5" y2="9.5"/><line x1="15.5" y1="9.5" x2="17" y2="9.5"/><line x1="7" y1="13.5" x2="9.5" y2="13.5"/><line x1="12.5" y1="13.5" x2="17" y2="13.5"/></svg>"#;

const VOLUME_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5.5L6.5 9.2H3.5a1 1 0 0 0-1 1v3.6a1 1 0 0 0 1 1h3L11 18.5V5.5z"/><path d="M15.2 8.8a4.5 4.5 0 0 1 0 6.4"/><path d="M18.3 6a8.2 8.2 0 0 1 0 12"/></svg>"#;

const MUTE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5.5L6.5 9.2H3.5a1 1 0 0 0-1 1v3.6a1 1 0 0 0 1 1h3L11 18.5V5.5z"/><line x1="15.5" y1="9.2" x2="21" y2="14.8"/><line x1="21" y1="9.2" x2="15.5" y2="14.8"/></svg>"#;

const FULLSCREEN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 9 4 4 9 4"/><polyline points="15 4 20 4 20 9"/><polyline points="20 15 20 20 15 20"/><polyline points="9 20 4 20 4 15"/></svg>"#;

const EXIT_FULLSCREEN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 4 9 9 4 9"/><polyline points="20 9 15 9 15 4"/><polyline points="15 20 15 15 20 15"/><polyline points="4 15 9 15 9 20"/></svg>"#;

const CLEAN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="M9 12l2 2 4-4"/></svg>"#;

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes = match path {
            "icons/play.svg" => Some(PLAY_SVG),
            "icons/pause.svg" => Some(PAUSE_SVG),
            "icons/next.svg" => Some(NEXT_SVG),
            "icons/danmaku.svg" => Some(DANMAKU_SVG),
            "icons/volume.svg" => Some(VOLUME_SVG),
            "icons/mute.svg" => Some(MUTE_SVG),
            "icons/fullscreen.svg" => Some(FULLSCREEN_SVG),
            "icons/exit_fullscreen.svg" => Some(EXIT_FULLSCREEN_SVG),
            "icons/clean.svg" => Some(CLEAN_SVG),
            _ => None,
        };
        Ok(bytes.map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
