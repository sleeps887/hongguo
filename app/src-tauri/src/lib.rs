mod decrypt;
mod service;
mod storage;
mod stream_proxy;

use hongguo_api::danmaku::{CommentPage, Danmaku, ReplyPage, SeriesReviewPage};
use hongguo_api::detail::RelatedSeries;
use hongguo_api::discover::{BrowseFilters, FeedPage};
use hongguo_api::rank::RankPage;
use hongguo_api::search::SearchPage;
use service::{
    AccountStatusDto, BrowseDto, PreparedStreamDto, QrPollDto, QrStartDto, SeriesDetailDto,
    SmsLoginResultDto,
};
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
    refresh: Option<bool>,
    filter_ids: Option<Vec<String>>,
) -> Result<FeedPage, String> {
    let fids = filter_ids.unwrap_or_default();
    service::fetch_recommend(
        &tab,
        session_id.as_deref().unwrap_or(""),
        offset.unwrap_or(0),
        refresh.unwrap_or(false),
        &fids,
    )
    .await
}

#[tauri::command]
fn get_account_status() -> AccountStatusDto {
    service::get_account_status()
}

#[tauri::command]
async fn logout_account() -> AccountStatusDto {
    service::logout_account().await
}

#[tauri::command]
async fn qr_login_start() -> Result<QrStartDto, String> {
    service::qr_login_start().await
}

#[tauri::command]
fn trigger_haptic(style: Option<String>) {
    #[cfg(target_os = "ios")]
    unsafe {
        use objc2::runtime::AnyObject;
        let kind = style.as_deref().unwrap_or("light");
        if kind == "selection" {
            let cls = objc2::class!(UISelectionFeedbackGenerator);
            let fb: *mut AnyObject = objc2::msg_send![cls, new];
            if !fb.is_null() {
                let _: () = objc2::msg_send![fb, prepare];
                let _: () = objc2::msg_send![fb, selectionChanged];
                let _: () = objc2::msg_send![fb, release];
            }
        } else {
            // UIImpactFeedbackStyle: Light=0, Medium=1, Heavy=2, Soft=3, Rigid=4
            let code: isize = match kind {
                "medium" => 1,
                "heavy" => 2,
                "soft" => 3,
                "rigid" => 4,
                _ => 0,
            };
            let cls = objc2::class!(UIImpactFeedbackGenerator);
            let alloc: *mut AnyObject = objc2::msg_send![cls, alloc];
            let fb: *mut AnyObject = objc2::msg_send![alloc, initWithStyle: code];
            if !fb.is_null() {
                let _: () = objc2::msg_send![fb, prepare];
                let _: () = objc2::msg_send![fb, impactOccurred];
                let _: () = objc2::msg_send![fb, release];
            }
        }
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = style;
    }
}

#[tauri::command]
async fn open_external_url(url: String) -> Result<bool, String> {
    let target = url.trim().to_string();
    if target.is_empty() {
        return Ok(false);
    }
    #[cfg(target_os = "ios")]
    {
        use objc2::runtime::AnyObject;
        use std::ffi::CString;
        unsafe {
            let cstr = CString::new(target.as_str()).map_err(|e| e.to_string())?;
            let ns_string_cls = objc2::class!(NSString);
            let ns_str: *mut AnyObject =
                objc2::msg_send![ns_string_cls, stringWithUTF8String: cstr.as_ptr()];
            let ns_url_cls = objc2::class!(NSURL);
            let ns_url: *mut AnyObject = objc2::msg_send![ns_url_cls, URLWithString: ns_str];
            if ns_url.is_null() {
                return Ok(false);
            }
            let app_cls = objc2::class!(UIApplication);
            let shared: *mut AnyObject = objc2::msg_send![app_cls, sharedApplication];
            if !shared.is_null() {
                let can: bool = objc2::msg_send![shared, canOpenURL: ns_url];
                if !can {
                    return Ok(false);
                }
                let empty_dict_cls = objc2::class!(NSDictionary);
                let opts: *mut AnyObject = objc2::msg_send![empty_dict_cls, dictionary];
                let nil: *mut AnyObject = std::ptr::null_mut();
                let _: () = objc2::msg_send![shared, openURL: ns_url, options: opts, completionHandler: nil];
                return Ok(true);
            }
        }
        return Ok(false);
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &target])
            .spawn();
        return Ok(true);
    }
    #[cfg(not(any(target_os = "ios", target_os = "windows")))]
    {
        Ok(false)
    }
}

#[tauri::command]
async fn qr_login_poll() -> Result<QrPollDto, String> {
    service::qr_login_poll().await
}

#[tauri::command]
async fn sms_send_code(mobile: String) -> Result<String, String> {
    service::sms_send_code(&mobile).await
}

#[tauri::command]
async fn sms_login(mobile: String, code: String) -> Result<SmsLoginResultDto, String> {
    service::sms_login(&mobile, &code).await
}

#[tauri::command]
async fn sms_mfa_poll() -> Result<SmsLoginResultDto, String> {
    service::sms_mfa_poll().await
}

#[tauri::command]
async fn sync_like(vid: String, series_id: String, digg: bool) {
    service::sync_interact_like(&vid, &series_id, digg).await;
}

#[tauri::command]
async fn sync_collect(series_id: String, collect: bool) {
    service::sync_interact_collect(&series_id, collect).await;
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
async fn get_related_series(series_id: String) -> Result<RelatedSeries, String> {
    service::fetch_related_series(&series_id).await
}

#[tauri::command]
async fn get_episode_comments(
    vid: String,
    series_id: String,
    cursor: Option<String>,
) -> Result<CommentPage, String> {
    service::fetch_episode_comments(&vid, &series_id, cursor.as_deref().unwrap_or("")).await
}

#[tauri::command]
async fn get_series_reviews(
    series_id: String,
    cursor: Option<String>,
) -> Result<SeriesReviewPage, String> {
    service::fetch_series_reviews(&series_id, cursor.as_deref().unwrap_or("")).await
}

#[tauri::command]
async fn get_comment_replies(
    mode: String,
    vid: Option<String>,
    series_id: String,
    comment_id: String,
    cursor: Option<String>,
) -> Result<ReplyPage, String> {
    service::fetch_comment_replies(
        &mode,
        vid.as_deref().unwrap_or(""),
        &series_id,
        &comment_id,
        cursor.as_deref().unwrap_or(""),
    )
    .await
}

#[tauri::command]
async fn get_danmaku(
    vid: String,
    series_id: String,
    duration_ms: Option<u64>,
) -> Result<Vec<Danmaku>, String> {
    service::fetch_danmaku(&vid, &series_id, duration_ms.unwrap_or(180_000)).await
}

#[tauri::command]
async fn prepare_stream(
    vid: String,
    definition: Option<u32>,
    lazy: Option<bool>,
) -> Result<PreparedStreamDto, String> {
    service::prepare_stream(&vid, definition, lazy.unwrap_or(false)).await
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
            service::start_warmup();

            // iOS 原生层全屏加固：禁用 WKWebView.scrollView 自动安全区缩进与顶层滚动，根除 iPhone 顶部/底部黑条
            #[cfg(target_os = "ios")]
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.with_webview(|wv| unsafe {
                    use objc2::runtime::AnyObject;
                    let webview = wv.inner() as *mut AnyObject;
                    if !webview.is_null() {
                        let _: () = objc2::msg_send![webview, setOpaque: true];
                        let scroll_view: *mut AnyObject = objc2::msg_send![webview, scrollView];
                        if !scroll_view.is_null() {
                            // UIScrollViewContentInsetAdjustmentNever = 2（消除 93pt 底部黑条，保持 scrollEnabled=true 不干扰手势分发）
                            let _: () = objc2::msg_send![scroll_view, setContentInsetAdjustmentBehavior: 2isize];
                            let _: () = objc2::msg_send![scroll_view, setAutomaticallyAdjustsScrollIndicatorInsets: false];
                            let _: () = objc2::msg_send![scroll_view, setBounces: false];
                        }
                    }
                    let vc = wv.view_controller() as *mut AnyObject;
                    if !vc.is_null() {
                        // UIRectEdgeAll = 15
                        let _: () = objc2::msg_send![vc, setEdgesForExtendedLayout: 15usize];
                        let _: () = objc2::msg_send![vc, setExtendedLayoutIncludesOpaqueBars: true];
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_proxy_origin,
            get_recommend,
            get_account_status,
            logout_account,
            qr_login_start,
            qr_login_poll,
            trigger_haptic,
            open_external_url,
            sms_send_code,
            sms_login,
            sms_mfa_poll,
            sync_like,
            sync_collect,
            get_browse,
            get_rank,
            search_series,
            get_series_detail,
            get_related_series,
            get_episode_comments,
            get_series_reviews,
            get_comment_replies,
            get_danmaku,
            prepare_stream,
            list_history,
            save_history,
            list_favorites,
            toggle_favorite
        ])
        .run(tauri::generate_context!())
        .expect("error while running hongguo-cross");
}
