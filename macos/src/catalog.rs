//! Pure-Rust official Hongguo API client backed by `hongguo-signer` + `hongguo-api` + `decrypt`.
//! Zero JVM, zero Python, zero WebView.

use crate::decrypt;
use gpui::{Image, ImageFormat};
use hongguo_api::client::ApiEnv;
use hongguo_api::danmaku::{self, CommentPage, Danmaku, SeriesReviewPage};
use hongguo_api::detail::{self, EpisodeList, SeriesMeta};
use hongguo_api::discover::{self, BrowseFilters, FeedPage, SelectorRow};
use hongguo_api::interact;
use hongguo_api::metasec::{self, SessionStore, sdi::SdiToken};
use hongguo_api::params::{
    DetailRequestPolicy, ModelRequestPolicy, PlayerModelScene, SingleModelRequest,
};
use hongguo_api::play_url::{self, PlayInfo};
use hongguo_api::rank::{self, RankPage, RankReq};
use hongguo_api::register::{self, REGISTER_ORIGIN, RegisterMaterial};
use hongguo_api::search::{self, SearchPage};
use hongguo_api::stream_pick::DecoderCapability;
use hongguo_common::AppResult;
use hongguo_common::model::ProxyConfig;
use hongguo_signer::device::{DeviceProfile, align_app_version, anonymous_profile, fresh_cdid};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MEM_CACHE_TTL: Duration = Duration::from_secs(180);
const MEM_CACHE_MAX: usize = 20;

type TtlMap<V> = Mutex<HashMap<String, (Instant, V)>>;

fn rank_cache() -> &'static TtlMap<RankPage> {
    static C: OnceLock<TtlMap<RankPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn recommend_cache() -> &'static TtlMap<FeedPage> {
    static C: OnceLock<TtlMap<FeedPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn danmaku_cache() -> &'static TtlMap<Vec<Danmaku>> {
    static C: OnceLock<TtlMap<Vec<Danmaku>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn ep_comments_cache() -> &'static TtlMap<CommentPage> {
    static C: OnceLock<TtlMap<CommentPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn reviews_cache() -> &'static TtlMap<SeriesReviewPage> {
    static C: OnceLock<TtlMap<SeriesReviewPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_get<V: Clone>(map: &TtlMap<V>, key: &str) -> Option<V> {
    let g = map.lock().unwrap_or_else(|e| e.into_inner());
    g.get(key)
        .filter(|(at, _)| at.elapsed() < MEM_CACHE_TTL)
        .map(|(_, v)| v.clone())
}

fn cache_put<V>(map: &TtlMap<V>, key: String, val: V) {
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    if g.len() >= MEM_CACHE_MAX {
        g.clear();
    }
    g.insert(key, (Instant::now(), val));
}

const MAX_CACHE_FILES: usize = 8;

fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join("Library/Application Support/HongguoNative");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn stream_cache_dir() -> PathBuf {
    let dir = app_data_dir().join("stream-cache");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn device_profile_path() -> PathBuf {
    app_data_dir().join("device-profile.json")
}

fn sdi_store_path() -> PathBuf {
    app_data_dir().join("metasec-sdi.json")
}

/// Persistent MetaSec v5 SDI token store on disk.
struct FileSessionStore {
    path: PathBuf,
    lock: Mutex<HashMap<String, SdiToken>>,
}

impl FileSessionStore {
    fn new(path: PathBuf) -> Self {
        let initial = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<HashMap<String, SdiToken>>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            lock: Mutex::new(initial),
        }
    }
}

impl SessionStore for FileSessionStore {
    fn load(&self, profile_key: &str) -> AppResult<Option<SdiToken>> {
        let map = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Ok(map.get(profile_key).cloned())
    }

    fn save(&self, profile_key: &str, token: &SdiToken) -> AppResult<()> {
        let mut map = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(profile_key.to_string(), token.clone());
        if let Ok(json) = serde_json::to_string_pretty(&*map) {
            let _ = std::fs::write(&self.path, json);
        }
        Ok(())
    }
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        metasec::configure_app(Arc::new(FileSessionStore::new(sdi_store_path())));
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

fn load_or_register_env() -> Result<ApiEnv, String> {
    static ENV: OnceLock<Mutex<Option<ApiEnv>>> = OnceLock::new();
    let slot = ENV.get_or_init(|| Mutex::new(None));
    {
        let guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(env) = guard.as_ref() {
            return Ok(env.clone());
        }
    }

    // 1. Try loading persisted registered DeviceProfile
    let path = device_profile_path();
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(mut profile) = serde_json::from_str::<DeviceProfile>(&raw)
        && register::has_registered_ids(&profile)
    {
        align_app_version(&mut profile);
        let env = ApiEnv {
            proxy: ProxyConfig::default(),
            device: profile,
            cookie: None,
            x_tt_token: None,
        };
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(env.clone());
        return Ok(env);
    }

    // 2. Register a fresh official device identity via pure Rust TT-Encrypt V5
    let anon = ApiEnv {
        proxy: ProxyConfig::default(),
        device: anonymous_profile(&fresh_cdid()),
        cookie: None,
        x_tt_token: None,
    };
    let material = RegisterMaterial::mint();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let reg = runtime()
        .block_on(register::register_material(
            &anon,
            &material,
            REGISTER_ORIGIN,
            now_ms,
        ))
        .map_err(|e| format!("设备注册失败: {e:?}"))?;

    let mut profile = DeviceProfile::fresh_register_profile(&reg.cdid, &reg.openudid);
    profile.set("device_id", &reg.device_id);
    profile.set("iid", &reg.install_id);
    if let Some(ref egdi) = reg.klink_egdi
        && !egdi.is_empty()
    {
        profile.set("klink_egdi", egdi);
    }
    if !reg.ttreq.is_empty() {
        profile.set_ttreq(Some(reg.ttreq.clone()));
    }
    align_app_version(&mut profile);

    if let Ok(json) = serde_json::to_string_pretty(&profile) {
        let _ = std::fs::write(&path, json);
    }

    let env = ApiEnv {
        proxy: ProxyConfig::default(),
        device: profile,
        cookie: None,
        x_tt_token: None,
    };
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(env.clone());
    Ok(env)
}

/// Official rank listing (`cell/change/v`) with dynamic tabs, sub-boards, and pagination.
pub fn fetch_rank(
    selected: &str,
    sub: &str,
    offset: i64,
    session_id: &str,
    rank_version: &str,
) -> Result<RankPage, String> {
    let cache_key = if offset == 0 && session_id.is_empty() {
        Some(format!("{selected}|{sub}"))
    } else {
        None
    };
    if let Some(ref k) = cache_key
        && let Some(hit) = cache_get(rank_cache(), k)
    {
        return Ok(hit);
    }
    let env = load_or_register_env()?;
    let req = RankReq {
        selected,
        sub,
        panel: None,
        background: None,
        offset,
        session_id,
        rank_version,
    };
    let page = runtime()
        .block_on(rank::fetch_rank_ex(req, &env))
        .map_err(|e| format!("加载榜单失败: {e}"))?;
    if let Some(k) = cache_key {
        cache_put(rank_cache(), k, page.clone());
    }
    Ok(page)
}

fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .tcp_nodelay(true)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(16)
            .pool_idle_timeout(Duration::from_secs(90))
            .user_agent(hongguo_signer::video_ua())
            .build()
            .expect("http client")
    })
}

pub type BrowseBundle = (Option<Result<Vec<SelectorRow>, String>>, Result<FeedPage, String>);

/// Kick off runtime, multi-domain TLS pools, device profile, browse catalog, discovery feed ("16"),
/// and default ranking in parallel on a background thread at process entry.
static WARMUP_BROWSE: OnceLock<Mutex<Option<std::thread::JoinHandle<BrowseBundle>>>> =
    OnceLock::new();

pub fn start_cold_warmup() {
    let slot = WARMUP_BROWSE.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(std::thread::spawn(|| {
            let _ = http_client();
            let env = match load_or_register_env() {
                Ok(e) => e,
                Err(err) => return (None, Err(err)),
            };
            let env_p = env.clone();
            let env_b = env.clone();
            let env_rec = env.clone();
            let env_rk = env.clone();
            // Prioritize initial browse so homepage renders fastest without bandwidth contention;
            // stagger background warmup of discover ("16") and default rank right after browse finishes.
            let bundle = runtime().block_on(async move {
                let default_filters = BrowseFilters::default();
                let (p_res, f_res) = tokio::join!(
                    discover::fetch_browse_panel(&env_p),
                    discover::fetch_browse(&default_filters, 0, "", &env_b)
                );
                (
                    Some(p_res.map_err(|e| format!("加载筛选面板失败: {e}"))),
                    f_res.map_err(|e| format!("加载片库失败: {e}")),
                )
            });
            runtime().spawn(async move {
                let (rec_res, rk_res) = tokio::join!(
                    hongguo_api::recommend::fetch_recommend_feed("16", "", 0, &[], &env_rec),
                    rank::fetch_rank_ex(RankReq::default(), &env_rk)
                );
                if let Ok(page) = rec_res {
                    cache_put(recommend_cache(), "16".to_string(), page);
                }
                if let Ok(rk) = rk_res {
                    cache_put(rank_cache(), "|".to_string(), rk);
                }
            });
            bundle
        }));
    }
}

pub fn take_cold_warmup_browse() -> Option<BrowseBundle> {
    let slot = WARMUP_BROWSE.get()?;
    let handle = slot.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    handle.join().ok()
}

/// Parallel fetch of browse filter panel (optional) and first page of catalog.
pub fn fetch_browse_bundle(
    need_panel: bool,
    filters: &BrowseFilters,
    offset: i64,
    session_id: &str,
) -> BrowseBundle {
    let env = match load_or_register_env() {
        Ok(e) => e,
        Err(err) => return (None, Err(err)),
    };
    let filters = filters.clone();
    let session_id = session_id.to_string();
    runtime().block_on(async move {
        if need_panel {
            let env_p = env.clone();
            let (p_res, f_res) = tokio::join!(
                discover::fetch_browse_panel(&env_p),
                discover::fetch_browse(&filters, offset, &session_id, &env)
            );
            (
                Some(p_res.map_err(|e| format!("加载筛选面板失败: {e}"))),
                f_res.map_err(|e| format!("加载片库失败: {e}")),
            )
        } else {
            let f_res = discover::fetch_browse(&filters, offset, &session_id, &env).await;
            (None, f_res.map_err(|e| format!("加载片库失败: {e}")))
        }
    })
}

/// Official full-site search (`search/tab/v`).
/// Hongguo's search API returns ~6-10 items per page regardless of `count`; on initial searches
/// (`offset == 0`) we automatically fetch up to 4 pages (up to ~30 deduplicated series) so
/// multi-season franchises (e.g. 第1季..第8季) appear completely without clicking "加载更多" repeatedly.
pub fn search_series(query: &str, offset: i64, search_id: &str) -> Result<SearchPage, String> {
    let env = load_or_register_env()?;
    let q = query.to_string();
    let initial_sid = search_id.to_string();
    runtime().block_on(async move {
        let mut page = search::search_series(&q, offset, &initial_sid, &env)
            .await
            .map_err(|e| format!("搜索失败: {e}"))?;
        if offset == 0
            && page.has_more
            && !page.search_id.is_empty()
            && page.next_offset > 0
            && page.items.len() < 18
            && let Ok(next) = search::search_series(&q, page.next_offset, &page.search_id, &env).await
        {
            let mut seen: std::collections::HashSet<String> =
                page.items.iter().map(|i| i.series_id.clone()).collect();
            let mut added = 0usize;
            for it in next.items {
                if seen.insert(it.series_id.clone()) {
                    page.items.push(it);
                    added += 1;
                }
            }
            page.has_more = next.has_more && added > 0;
            page.next_offset = next.next_offset;
            if !next.search_id.is_empty() {
                page.search_id = next.search_id;
            }
        }
        Ok(page)
    })
}

/// Official discovery recommendation feed (`bookmall/tab/v` & `bookmall/cell/change/v`).
/// `tab`: `"16"` = 推荐, `"36"` = 漫剧, `"39"` = 真人剧.
pub fn fetch_recommend(tab: &str, session_id: &str, offset: i64) -> Result<FeedPage, String> {
    if offset == 0
        && session_id.is_empty()
        && let Some(hit) = cache_get(recommend_cache(), tab)
    {
        return Ok(hit);
    }
    let env = load_or_register_env()?;
    let page = runtime()
        .block_on(hongguo_api::recommend::fetch_recommend_feed(
            tab,
            session_id,
            offset,
            &[],
            &env,
        ))
        .map_err(|e| format!("加载发现流失败: {e}"))?;
    if offset == 0 && session_id.is_empty() {
        cache_put(recommend_cache(), tab.to_string(), page.clone());
    }
    Ok(page)
}

/// Complete series metadata + full episode list.
#[derive(Clone)]
pub struct DramaDetail {
    pub meta: SeriesMeta,
    pub episodes: EpisodeList,
}

pub fn fetch_detail(series_id: &str) -> Result<DramaDetail, String> {
    static DETAIL_CACHE: OnceLock<Mutex<HashMap<String, DramaDetail>>> = OnceLock::new();
    let cache = DETAIL_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(series_id)
        .cloned()
    {
        return Ok(hit);
    }

    let env = load_or_register_env()?;
    let sid = series_id.to_string();
    let result = runtime().block_on(async move {
        let detail = detail::fetch_series_detail(&sid, false, Default::default(), &env)
            .await
            .map_err(|e| format!("加载剧集详情失败: {e}"))?;
        let episodes = match detail.episodes {
            Some(list) if !list.episodes.is_empty() => list,
            _ => detail::fetch_episode_list(&sid, DetailRequestPolicy::default(), &env)
                .await
                .map_err(|e| format!("加载选集列表失败: {e}"))?,
        };
        Ok::<DramaDetail, String>(DramaDetail {
            meta: detail.metadata,
            episodes,
        })
    })?;

    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() >= 24 {
        guard.clear();
    }
    guard.insert(series_id.to_string(), result.clone());
    Ok(result)
}

/// Fetch episode danmaku via official rolling-window protocol (cached in memory per vid).
pub fn fetch_danmaku(vid: &str, series_id: &str, duration_ms: u64) -> Result<Vec<Danmaku>, String> {
    if let Some(hit) = cache_get(danmaku_cache(), vid) {
        return Ok(hit);
    }
    let env = load_or_register_env()?;
    let vid_owned = vid.to_string();
    let sid = series_id.to_string();
    let all = runtime().block_on(async move {
        let mut all = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut start_ms = 0u64;
        let mut cursor = String::new();
        for _ in 0..2 {
            let page = danmaku::fetch_danmaku_window_page(
                &vid_owned,
                &sid,
                start_ms,
                duration_ms,
                &cursor,
                &env,
            )
            .await
            .map_err(|e| format!("加载弹幕失败: {e}"))?;
            for item in page.items {
                if seen.insert(item.comment_id.clone()) {
                    all.push(item);
                }
            }
            if !page.has_more && (page.next_start_ms == 0 || page.next_start_ms <= start_ms) {
                break;
            }
            if page.next_start_ms > start_ms {
                start_ms = page.next_start_ms;
            }
            if page.next_cursor.is_empty() {
                break;
            }
            cursor = page.next_cursor;
        }
        all.sort_by_key(|d| d.offset_ms);
        Ok::<Vec<Danmaku>, String>(all)
    })?;
    cache_put(danmaku_cache(), vid.to_string(), all.clone());
    Ok(all)
}

/// Fetch episode comments page (`group_id = vid`, `book_id = series_id`).
pub fn fetch_episode_comments(
    vid: &str,
    series_id: &str,
    cursor: &str,
) -> Result<CommentPage, String> {
    if cursor.is_empty()
        && let Some(hit) = cache_get(ep_comments_cache(), vid)
    {
        return Ok(hit);
    }
    let env = load_or_register_env()?;
    let vid_owned = vid.to_string();
    let sid = series_id.to_string();
    let cur = cursor.to_string();
    let page = runtime()
        .block_on(danmaku::fetch_comments_page(&vid_owned, &sid, &cur, &env))
        .map_err(|e| format!("加载单集评论失败: {e}"))?;
    if cursor.is_empty() {
        cache_put(ep_comments_cache(), vid.to_string(), page.clone());
    }
    Ok(page)
}

/// Fetch series-level reviews, score, and tag statistics (`group_id = series_id`).
pub fn fetch_series_reviews(series_id: &str, cursor: &str) -> Result<SeriesReviewPage, String> {
    if cursor.is_empty()
        && let Some(hit) = cache_get(reviews_cache(), series_id)
    {
        return Ok(hit);
    }
    let env = load_or_register_env()?;
    let sid = series_id.to_string();
    let cur = cursor.to_string();
    let page = runtime()
        .block_on(danmaku::fetch_series_comments_page(&sid, &cur, &env))
        .map_err(|e| format!("加载剧评失败: {e}"))?;
    if cursor.is_empty() {
        cache_put(reviews_cache(), series_id.to_string(), page.clone());
    }
    Ok(page)
}

/// Best-effort remote video like sync (silently ignored when anonymous/not logged in).
pub fn try_digg_video_remote(vid: String, series_id: String, digg: bool) {
    if let Ok(env) = load_or_register_env() {
        let _ = runtime().block_on(interact::digg_video(&vid, &series_id, digg, &env));
    }
}

/// Best-effort remote series collection sync (silently ignored when anonymous/not logged in).
pub fn try_collect_series_remote(series_id: String, collect: bool) {
    if let Ok(env) = load_or_register_env() {
        let _ = runtime().block_on(interact::collect_series(&series_id, collect, &env));
    }
}

#[allow(dead_code)]
pub struct PreparedMedia {
    pub path: PathBuf,
    pub definition: u32,
    #[allow(dead_code)]
    pub available_definitions: Vec<u32>,
    pub codec: String,
    #[allow(dead_code)]
    pub dimensions: Option<(u32, u32)>,
}

/// Background prefetch of play models for the first N episodes when opening a series detail page,
/// so clicking Play hits memory cache in 0ms without waiting for signing or API round-trips.
pub fn prefetch_series_models(vids: Vec<String>) {
    let vids: Vec<String> = vids.into_iter().filter(|v| !v.is_empty()).take(10).collect();
    if vids.is_empty() {
        return;
    }
    let Ok(env) = load_or_register_env() else {
        return;
    };
    let cap = DecoderCapability::full();
    let pairs: Vec<(i64, String)> = vids
        .into_iter()
        .map(|v| (play_url::feed_content_type(&v).unwrap_or(1), v))
        .collect();
    let policy = ModelRequestPolicy {
        scoped_batch: false,
        grouped_ids: true,
        ..Default::default()
    };
    let _ = runtime().block_on(play_url::fetch_play_scene(
        &pairs,
        PlayerModelScene::Player,
        None,
        cap,
        policy,
        &env,
    ));
}

async fn resolve_play_info(
    vid: &str,
    definition: Option<u32>,
    env: &ApiEnv,
) -> Result<PlayInfo, String> {
    let cap = DecoderCapability::full();

    // 1. Check batch cache first (0ms hit if prefetched)
    if let Some(hit) = play_url::cached_play(vid, definition, cap) {
        return Ok(hit);
    }

    let ct = play_url::feed_content_type(vid).unwrap_or(1);

    // 2. True race via tokio::select! (8s cap):
    //    single-model vs unscoped grouped batch (`multi_video_model/v1/` — proven hit for both ct=1 & ct=1004).
    let vid_s = vid.to_string();
    let vid_b = vid.to_string();
    let env_s = env.clone();
    let env_b = env.clone();

    let mut single_fut = Box::pin(tokio::time::timeout(
        Duration::from_secs(8),
        play_url::fetch_play_url(&vid_s, definition, cap, SingleModelRequest::default(), &env_s),
    ));
    let mut batch_fut = Box::pin(tokio::time::timeout(Duration::from_secs(8), async move {
        let policy = ModelRequestPolicy {
            scoped_batch: false,
            grouped_ids: true,
            ..Default::default()
        };
        play_url::fetch_play_scene(
            &[(ct, vid_b.clone())],
            PlayerModelScene::Player,
            None,
            cap,
            policy,
            &env_b,
        )
        .await?;
        play_url::cached_play(&vid_b, definition, cap)
            .ok_or_else(|| hongguo_common::AppError::EmptyResponse("batch miss".into()))
    }));

    tokio::select! {
        r_single = &mut single_fut => {
            if let Ok(Ok(info)) = r_single {
                return Ok(info);
            }
            if let Ok(Ok(info)) = batch_fut.await {
                return Ok(info);
            }
        }
        r_batch = &mut batch_fut => {
            if let Ok(Ok(info)) = r_batch {
                return Ok(info);
            }
            if let Ok(Ok(info)) = single_fut.await {
                return Ok(info);
            }
        }
    }

    // 3. Fallback race (6s cap): scoped Player batch vs unscoped batch with alternate content_type (1 <-> 1004)
    let alt_ct = if ct == 1004 { 1 } else { 1004 };
    let vid_p = vid.to_string();
    let vid_a = vid.to_string();
    let env_p = env.clone();
    let env_a = env.clone();

    let mut scoped_fut = Box::pin(tokio::time::timeout(Duration::from_secs(6), async move {
        let policy = ModelRequestPolicy {
            scoped_batch: true,
            grouped_ids: true,
            ..Default::default()
        };
        play_url::fetch_play_scene(
            &[(ct, vid_p.clone())],
            PlayerModelScene::Player,
            None,
            cap,
            policy,
            &env_p,
        )
        .await?;
        play_url::cached_play(&vid_p, definition, cap)
            .ok_or_else(|| hongguo_common::AppError::EmptyResponse("scoped miss".into()))
    }));
    let mut alt_fut = Box::pin(tokio::time::timeout(Duration::from_secs(6), async move {
        let policy = ModelRequestPolicy {
            scoped_batch: false,
            grouped_ids: true,
            ..Default::default()
        };
        play_url::fetch_play_scene(
            &[(alt_ct, vid_a.clone())],
            PlayerModelScene::Player,
            None,
            cap,
            policy,
            &env_a,
        )
        .await?;
        play_url::cached_play(&vid_a, definition, cap)
            .ok_or_else(|| hongguo_common::AppError::EmptyResponse("alt_ct miss".into()))
    }));

    tokio::select! {
        r_p = &mut scoped_fut => {
            if let Ok(Ok(info)) = r_p {
                return Ok(info);
            }
            if let Ok(Ok(info)) = alt_fut.await {
                return Ok(info);
            }
        }
        r_a = &mut alt_fut => {
            if let Ok(Ok(info)) = r_a {
                return Ok(info);
            }
            if let Ok(Ok(info)) = scoped_fut.await {
                return Ok(info);
            }
        }
    }

    Err(format!("暂无法获取播放地址 (vid={vid}, ct={ct})"))
}

fn episode_inflight_lock(key: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() > 64 {
        guard.retain(|_, v| Arc::strong_count(v) > 1);
    }
    guard
        .entry(key.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Fast local disk cache lookup BEFORE any network/signing calls (0ms hit on prefetched episodes).
fn find_cached_mp4(
    cache_dir: &std::path::Path,
    safe_vid: &str,
    definition: Option<u32>,
) -> Option<(PathBuf, u32)> {
    if let Some(def) = definition {
        let p = cache_dir.join(format!("{safe_vid}_{def}p.mp4"));
        if p.is_file() && p.metadata().map(|m| m.len() > 0).unwrap_or(false) {
            return Some((p, def));
        }
        return None;
    }
    // Auto (highest): pick highest cached resolution for this vid
    let prefix = format!("{safe_vid}_");
    let entries = std::fs::read_dir(cache_dir).ok()?;
    let mut best: Option<(u32, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.metadata().map(|m| m.len() == 0).unwrap_or(true) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix(&prefix)
            && let Some(num_str) = rest.strip_suffix("p.mp4")
            && let Ok(def) = num_str.parse::<u32>()
            && best.as_ref().is_none_or(|(b, _)| def > *b)
        {
            best = Some((def, path));
        }
    }
    best.map(|(def, path)| (path, def))
}

/// Register an episode with the local loopback HTTP Range streaming decryption proxy.
/// Only fetches the initial ~256 KB `moov` header (zero full-file wait, instant seek).
pub struct PreparedStream {
    pub url: String,
    pub definition: u32,
    pub codec: String,
}

pub fn prepare_episode_stream(vid: &str, definition: Option<u32>) -> Result<PreparedStream, String> {
    let cache_key = format!("{vid}_{}", definition.unwrap_or(0));
    let rt = runtime();
    if let Some((url, def, codec)) =
        rt.block_on(crate::stream_proxy::lookup_registered(&cache_key))
    {
        return Ok(PreparedStream {
            url,
            definition: def,
            codec,
        });
    }

    let env = load_or_register_env()?;
    let vid_owned = vid.to_string();
    rt.block_on(async move {
        let info = resolve_play_info(&vid_owned, definition, &env).await?;
        let key = if info.encrypted {
            let key_hex = decrypt::unwrap_spade_v1(&info.key_material, false)
                .or_else(|| {
                    let s = std::str::from_utf8(&info.key_material).ok()?;
                    decrypt::spade_a_to_key(s).ok().map(hex::encode)
                })
                .ok_or_else(|| "spade_a 解包失败".to_string())?;
            let key_vec = hex::decode(key_hex.trim()).map_err(|e| format!("密钥 hex 错误: {e}"))?;
            let k: [u8; 16] = key_vec
                .try_into()
                .map_err(|_| "内容密钥长度不是 16 字节".to_string())?;
            Some(k)
        } else {
            None
        };
        let local_url = crate::stream_proxy::register_stream(
            cache_key,
            info.definition,
            info.codec.clone(),
            http_client().clone(),
            info.url,
            key,
        )
        .await?;
        Ok(PreparedStream {
            url: local_url,
            definition: info.definition,
            codec: info.codec,
        })
    })
}

/// Fetch signed play URL, download encrypted stream if not cached, decrypt in pure Rust,
/// and return a local playable MP4 path for macOS AVPlayer (native HEVC/H.264 HW decode).
#[allow(dead_code)]
pub fn prepare_episode_mp4(vid: &str, definition: Option<u32>) -> Result<PreparedMedia, String> {
    let cache_dir = stream_cache_dir();
    let safe_vid: String = vid.chars().filter(|c| c.is_ascii_digit()).collect();
    if safe_vid.is_empty() {
        return Err("无效的 vid".into());
    }

    // 1. Instant 0ms disk cache fast-path (no network, no signing)
    if let Some((path, def)) = find_cached_mp4(&cache_dir, &safe_vid, definition) {
        return Ok(PreparedMedia {
            path,
            definition: def,
            available_definitions: vec![def],
            codec: String::new(),
            dimensions: None,
        });
    }

    // 2. Single-flight lock per (vid, quality) so background prefetch & foreground click never collide
    let lock_key = format!("{safe_vid}_{}", definition.unwrap_or(0));
    let flight = episode_inflight_lock(&lock_key);
    let _guard = flight.lock().unwrap_or_else(|e| e.into_inner());

    // Re-check disk cache after acquiring lock (background prefetch may have just finished)
    if let Some((path, def)) = find_cached_mp4(&cache_dir, &safe_vid, definition) {
        return Ok(PreparedMedia {
            path,
            definition: def,
            available_definitions: vec![def],
            codec: String::new(),
            dimensions: None,
        });
    }

    let env = load_or_register_env()?;
    let vid_owned = vid.to_string();
    let info: PlayInfo = runtime().block_on(resolve_play_info(&vid_owned, definition, &env))?;

    let mut defs: Vec<u32> = info.definitions.iter().map(|d| d.value).collect();
    defs.sort_unstable();
    defs.dedup();
    defs.reverse();

    let out_path = cache_dir.join(format!("{safe_vid}_{}p.mp4", info.definition));
    if out_path.is_file() && out_path.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(PreparedMedia {
            path: out_path,
            definition: info.definition,
            available_definitions: defs,
            codec: info.codec,
            dimensions: None,
        });
    }

    // Download stream bytes
    let mut bytes = runtime()
        .block_on(download_bytes(&info.url))
        .map_err(|e| format!("下载视频流失败: {e}"))?;

    if info.encrypted {
        let key_hex = decrypt::unwrap_spade_v1(&info.key_material, false)
            .or_else(|| {
                let s = std::str::from_utf8(&info.key_material).ok()?;
                decrypt::spade_a_to_key(s).ok().map(hex::encode)
            })
            .ok_or_else(|| "spade_a 解包失败".to_string())?;
        let key_vec = hex::decode(key_hex.trim()).map_err(|e| format!("密钥 hex 错误: {e}"))?;
        let key: [u8; 16] = key_vec
            .try_into()
            .map_err(|_| "内容密钥长度不是 16 字节".to_string())?;
        decrypt::decrypt_mp4_in_place(&mut bytes, &key)?;
    }

    let dims = decrypt::probe_mp4_dimensions(&bytes);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = cache_dir.join(format!("{safe_vid}_{}p.{stamp}.part", info.definition));
    std::fs::write(&tmp_path, &bytes).map_err(|e| format!("写入缓存失败: {e}"))?;
    std::fs::rename(&tmp_path, &out_path).map_err(|e| format!("提交缓存失败: {e}"))?;
    prune_cache(&cache_dir, MAX_CACHE_FILES);

    Ok(PreparedMedia {
        path: out_path,
        definition: info.definition,
        available_definitions: defs,
        codec: info.codec,
        dimensions: dims,
    })
}

/// Fast pooled HTTP/2 single-stream download (avoids CDN Range throttling/stalls).
async fn download_bytes(url: &str) -> Result<Vec<u8>, String> {
    let resp = http_client()
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

fn prune_cache(dir: &std::path::Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "mp4"))
        .filter_map(|p| {
            let mtime = p.metadata().ok()?.modified().ok()?;
            Some((mtime, p))
        })
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by_key(|(t, _)| *t);
    for (_, path) in files.iter().take(files.len() - keep) {
        let _ = std::fs::remove_file(path);
    }
}

/// Transcode HEIC / AVIF / any macOS-supported image bytes into JPEG via native ImageIO (thread-safe, zero subprocess).
fn transcode_to_jpeg_imageio(raw: &[u8]) -> Option<Vec<u8>> {
    use std::ffi::c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataCreate(
            allocator: *const c_void,
            bytes: *const u8,
            length: isize,
        ) -> *const c_void;
        fn CFDataCreateMutable(allocator: *const c_void, capacity: isize) -> *mut c_void;
        fn CFDataGetLength(the_data: *const c_void) -> isize;
        fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: bool,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }
    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageSourceCreateWithData(
            data: *const c_void,
            options: *const c_void,
        ) -> *const c_void;
        fn CGImageSourceCreateImageAtIndex(
            isrc: *const c_void,
            index: usize,
            options: *const c_void,
        ) -> *const c_void;
        fn CGImageDestinationCreateWithData(
            data: *mut c_void,
            uti: *const c_void,
            count: usize,
            options: *const c_void,
        ) -> *mut c_void;
        fn CGImageDestinationAddImage(
            idst: *mut c_void,
            image: *const c_void,
            properties: *const c_void,
        );
        fn CGImageDestinationFinalize(idst: *mut c_void) -> bool;
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGImageRelease(image: *const c_void);
    }

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const UTI_JPEG: &[u8] = b"public.jpeg";

    unsafe {
        let cf_in = CFDataCreate(std::ptr::null(), raw.as_ptr(), raw.len() as isize);
        if cf_in.is_null() {
            return None;
        }
        let src = CGImageSourceCreateWithData(cf_in, std::ptr::null());
        CFRelease(cf_in);
        if src.is_null() {
            return None;
        }
        let img = CGImageSourceCreateImageAtIndex(src, 0, std::ptr::null());
        CFRelease(src);
        if img.is_null() {
            return None;
        }
        let cf_out = CFDataCreateMutable(std::ptr::null(), 0);
        let uti = CFStringCreateWithBytes(
            std::ptr::null(),
            UTI_JPEG.as_ptr(),
            UTI_JPEG.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        );
        let dst = CGImageDestinationCreateWithData(cf_out, uti, 1, std::ptr::null());
        CFRelease(uti);
        let ok = if !dst.is_null() {
            CGImageDestinationAddImage(dst, img, std::ptr::null());
            let finalized = CGImageDestinationFinalize(dst);
            CFRelease(dst);
            finalized
        } else {
            false
        };
        CGImageRelease(img);
        let out = if ok {
            let len = CFDataGetLength(cf_out) as usize;
            let ptr = CFDataGetBytePtr(cf_out);
            if !ptr.is_null() && len > 0 {
                Some(std::slice::from_raw_parts(ptr, len).to_vec())
            } else {
                None
            }
        } else {
            None
        };
        CFRelease(cf_out);
        out
    }
}

/// Download poster cover image purely in memory (zero disk writes; supports JPEG/PNG/WebP + HEIC via ImageIO).
pub fn fetch_cover(url: &str) -> Option<Arc<Image>> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return None;
    }
    let url_owned = url.to_string();
    let data = runtime().block_on(async move {
        let resp = http_client()
            .get(&url_owned)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let bytes = resp.bytes().await.ok()?;
        (bytes.len() <= 4 * 1024 * 1024).then(|| bytes.to_vec())
    })?;
    let (format, final_bytes) = match data.as_slice() {
        [0xff, 0xd8, 0xff, ..] => (ImageFormat::Jpeg, data),
        [0x89, b'P', b'N', b'G', ..] => (ImageFormat::Png, data),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => (ImageFormat::Webp, data),
        _ => (ImageFormat::Jpeg, transcode_to_jpeg_imageio(&data)?),
    };
    Some(Arc::new(Image::from_bytes(format, final_bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "live end-to-end test against official Hongguo API"]
    fn live_official_api_end_to_end() {
        let t0 = std::time::Instant::now();
        let (panel_res, page_res) = fetch_browse_bundle(true, &BrowseFilters::default(), 0, "");
        let panel = panel_res.unwrap().expect("browse panel");
        let page = page_res.expect("browse feed");
        assert!(!panel.is_empty(), "selector rows should not be empty");
        assert!(!page.items.is_empty(), "browse items should not be empty");
        let first = &page.items[0];
        println!(
            "[{:?}] Browse panel={} rows, first={} ({}) {} eps, cover={}",
            t0.elapsed(),
            panel.len(),
            first.title,
            first.series_id,
            first.episode_cnt,
            first.cover
        );

        let cover_img = fetch_cover(&first.cover);
        assert!(cover_img.is_some(), "cover (including HEIC) must decode");
        println!("[{:?}] Cover decoded OK", t0.elapsed());

        let rank = fetch_rank("", "", 0, "", "").expect("rank page");
        assert!(!rank.items.is_empty(), "rank items should not be empty");
        println!(
            "[{:?}] Rank tabs={}, items={}, first={}",
            t0.elapsed(),
            rank.tabs.len(),
            rank.items.len(),
            rank.items[0].title
        );

        let search = search_series("总裁", 0, "").expect("search");
        assert!(!search.items.is_empty(), "search items should not be empty");
        println!("[{:?}] Search hits={}", t0.elapsed(), search.items.len());

        let detail = fetch_detail(&first.series_id).expect("detail");
        assert!(!detail.episodes.episodes.is_empty(), "episodes should not be empty");
        let ep1 = &detail.episodes.episodes[0];
        println!(
            "[{:?}] Detail: {} | {} eps | ep1 vid={}",
            t0.elapsed(),
            detail.meta.title,
            detail.episodes.episodes.len(),
            ep1.vid
        );

        let t_stream = std::time::Instant::now();
        let stream = prepare_episode_stream(&ep1.vid, None).expect("prepare streaming proxy");
        println!(
            "[{:?}] Streaming URL ready in {:?}: {} ({}p, codec={})",
            t0.elapsed(),
            t_stream.elapsed(),
            stream.url,
            stream.definition,
            stream.codec
        );
        // Verify AVPlayer-style 0-1 probe and 256KB Range fetch from our local proxy
        let probe_status = runtime().block_on(async {
            let r = http_client()
                .get(&stream.url)
                .header(reqwest::header::RANGE, "bytes=0-1")
                .send()
                .await
                .expect("proxy range probe");
            (r.status().as_u16(), r.bytes().await.expect("bytes").len())
        });
        assert_eq!(probe_status, (206, 2));
        println!("[{:?}] Proxy 206 Range probe OK: {:?}", t0.elapsed(), probe_status);

        let dm = fetch_danmaku(&ep1.vid, &first.series_id, 180_000).expect("danmaku");
        let ep_c = fetch_episode_comments(&ep1.vid, &first.series_id, "").expect("ep comments");
        let rev = fetch_series_reviews(&first.series_id, "").expect("series reviews");
        println!(
            "[{:?}] Danmaku={}, EpComments={} (total={}), Reviews={} (score={})",
            t0.elapsed(),
            dm.len(),
            ep_c.items.len(),
            ep_c.total,
            rev.page.items.len(),
            rev.score
        );
    }
}
