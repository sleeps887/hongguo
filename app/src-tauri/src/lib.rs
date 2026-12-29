mod decrypt;
mod service;
mod storage;
mod stream_proxy;

use hongguo_api::discover::{BrowseFilters, FeedPage};
use hongguo_api::rank::RankPage;
use hongguo_api::search::SearchPage;
use service::{BrowseDto, PreparedStreamDto, SeriesDetailDto};
use storage::{FavoriteItem, HistoryItem};
use tauri::Manager;

#[tauri::command]
async fn get_proxy_origin() -> String {
    stream_proxy::proxy_origin().await
}

#[tauri::command]
async fn get_recommend(
    tab: String,
    session_id: Option<String>,
    offset: Option<i64>,
) -> Result<FeedPage, String> {
    service::fetch_recommend(&tab, session_id.as_deref().unwrap_or(""), offset.unwrap_or(0)).await
}

#[tauri::command]
async fn get_browse(
    need_panel: bool,
    filters: Option<BrowseFilters>,
    offset: Option<i64>,
    session_id: Option<String>,
) -> Result<BrowseDto, String> {
    service::fetch_browse(
        need_panel,
        filters.unwrap_or_default(),
        offset.unwrap_or(0),
        session_id.as_deref().unwrap_or(""),
    )
    .await
}

#[tauri::command]
async fn get_rank(
    selected: Option<String>,
    sub: Option<String>,
    offset: Option<i64>,
    session_id: Option<String>,
    rank_version: Option<String>,
) -> Result<RankPage, String> {
    service::fetch_rank(
        selected.as_deref().unwrap_or(""),
        sub.as_deref().unwrap_or(""),
        offset.unwrap_or(0),
        session_id.as_deref().unwrap_or(""),
        rank_version.as_deref().unwrap_or(""),
    )
    .await
}

#[tauri::command]
async fn search_series(
    query: String,
    offset: Option<i64>,
    search_id: Option<String>,
) -> Result<SearchPage, String> {
    service::search_series(&query, offset.unwrap_or(0), search_id.as_deref().unwrap_or("")).await
}

#[tauri::command]
async fn get_series_detail(series_id: String) -> Result<SeriesDetailDto, String> {
    service::fetch_detail(&series_id).await
}

#[tauri::command]
async fn prepare_stream(vid: String, definition: Option<u32>) -> Result<PreparedStreamDto, String> {
    service::prepare_stream(&vid, definition).await
}

#[tauri::command]
fn list_history() -> Vec<HistoryItem> {
    storage::list_history()
}

#[tauri::command]
fn save_history(item: HistoryItem) {
    storage::upsert_history(item);
}

#[tauri::command]
fn list_favorites() -> Vec<FavoriteItem> {
    storage::list_favorites()
}

#[tauri::command]
fn toggle_favorite(item: FavoriteItem) -> bool {
    storage::toggle_favorite(item)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("hongguo-cross"));
            service::init(dir.clone());
            storage::init(dir);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_proxy_origin,
            get_recommend,
            get_browse,
            get_rank,
            search_series,
            get_series_detail,
            prepare_stream,
            list_history,
            save_history,
            list_favorites,
            toggle_favorite
        ])
        .run(tauri::generate_context!())
        .expect("error while running hongguo-cross");
}
