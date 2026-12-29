//! 本地观看历史与收藏持久化（跨 Windows / Android / iOS）。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub series_id: String,
    pub title: String,
    pub cover: String,
    pub episode: u32,
    pub vid: String,
    pub total_episodes: u32,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteItem {
    pub series_id: String,
    pub title: String,
    pub cover: String,
    pub total_episodes: u32,
    pub added_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LibraryData {
    history: Vec<HistoryItem>,
    favorites: Vec<FavoriteItem>,
}

struct LibraryStore {
    path: PathBuf,
    data: Mutex<LibraryData>,
}

static STORE: OnceLock<LibraryStore> = OnceLock::new();

pub fn init(data_dir: PathBuf) {
    let path = data_dir.join("library.json");
    let data = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<LibraryData>(&s).ok())
        .unwrap_or_default();
    let _ = STORE.set(LibraryStore {
        path,
        data: Mutex::new(data),
    });
}

fn store() -> &'static LibraryStore {
    STORE.get_or_init(|| {
        let fallback = std::env::temp_dir().join("hongguo-cross-library.json");
        LibraryStore {
            path: fallback,
            data: Mutex::new(LibraryData::default()),
        }
    })
}

fn flush(path: &PathBuf, data: &LibraryData) {
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let _ = std::fs::write(path, json);
    }
}

pub fn list_history() -> Vec<HistoryItem> {
    let s = store();
    let g = s.data.lock().unwrap_or_else(|e| e.into_inner());
    g.history.clone()
}

pub fn upsert_history(item: HistoryItem) {
    let s = store();
    let mut g = s.data.lock().unwrap_or_else(|e| e.into_inner());
    g.history.retain(|x| x.series_id != item.series_id);
    g.history.insert(0, item);
    if g.history.len() > 200 {
        g.history.truncate(200);
    }
    flush(&s.path, &g);
}

pub fn list_favorites() -> Vec<FavoriteItem> {
    let s = store();
    let g = s.data.lock().unwrap_or_else(|e| e.into_inner());
    g.favorites.clone()
}

pub fn toggle_favorite(item: FavoriteItem) -> bool {
    let s = store();
    let mut g = s.data.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = g.favorites.iter().position(|x| x.series_id == item.series_id) {
        g.favorites.remove(pos);
        flush(&s.path, &g);
        false
    } else {
        g.favorites.insert(0, item);
        flush(&s.path, &g);
        true
    }
}
