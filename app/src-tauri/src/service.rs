//! 跨平台官方接口服务层（封装 hongguo-signer + hongguo-api + decrypt + stream_proxy）。

use crate::{decrypt, stream_proxy};
use hongguo_api::client::ApiEnv;
use hongguo_api::detail::{self, SeriesMeta};
use hongguo_api::discover::{self, BrowseFilters, FeedPage, SelectorRow};
use hongguo_api::metasec::{self, SessionStore, sdi::SdiToken};
use hongguo_api::params::{
    DetailRequestPolicy, ModelRequestPolicy, PlayerModelScene, SingleModelRequest,
};
use hongguo_api::play_url::{self, PlayInfo};
use hongguo_api::rank::{self, RankPage, RankReq};
use hongguo_api::recommend;
use hongguo_api::register::{self, REGISTER_ORIGIN, RegisterMaterial};
use hongguo_api::search::{self, SearchPage};
use hongguo_api::stream_pick::DecoderCapability;
use hongguo_common::AppResult;
use hongguo_common::model::{Episode, ProxyConfig};
use hongguo_signer::device::{DeviceProfile, align_app_version, anonymous_profile, fresh_cdid};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
static API_ENV: OnceLock<tokio::sync::Mutex<Option<ApiEnv>>> = OnceLock::new();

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

pub fn init(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let sdi_path = dir.join("metasec-sdi.json");
    metasec::configure_app(Arc::new(FileSessionStore::new(sdi_path)));
    let _ = DATA_DIR.set(dir);
}

fn data_dir() -> PathBuf {
    DATA_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("hongguo-cross"))
}

fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let builder = reqwest::Client::builder()
            .tcp_nodelay(true)
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(6))
            .pool_max_idle_per_host(16)
            .pool_idle_timeout(Duration::from_secs(90))
            .user_agent(hongguo_signer::video_ua());
        #[cfg(target_os = "android")]
        let builder = match hongguo_common::utils::tls::webpki_tls_config() {
            Ok(cfg) => builder.use_preconfigured_tls(cfg),
            Err(_) => builder,
        };
        builder.build().expect("http client")
    })
}

async fn load_or_register_env() -> Result<ApiEnv, String> {
    let slot = API_ENV.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = slot.lock().await;
    if let Some(env) = guard.as_ref() {
        return Ok(env.clone());
    }

    let path = data_dir().join("device-profile.json");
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
        *guard = Some(env.clone());
        return Ok(env);
    }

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

    let reg = register::register_material(&anon, &material, REGISTER_ORIGIN, now_ms)
        .await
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
    *guard = Some(env.clone());
    Ok(env)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseDto {
    pub panel: Option<Vec<SelectorRow>>,
    pub page: FeedPage,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesDetailDto {
    pub meta: SeriesMeta,
    pub episodes: Vec<Episode>,
    pub followed_cnt: i64,
    pub content_type: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedStreamDto {
    pub url: String,
    pub definition: u32,
    pub codec: String,
    pub available_definitions: Vec<u32>,
}

pub async fn fetch_recommend(tab: &str, session_id: &str, offset: i64) -> Result<FeedPage, String> {
    let env = load_or_register_env().await?;
    recommend::fetch_recommend_feed(tab, session_id, offset, &[], &env)
        .await
        .map_err(|e| format!("加载推荐失败: {e}"))
}

pub async fn fetch_browse(
    need_panel: bool,
    filters: BrowseFilters,
    offset: i64,
    session_id: &str,
) -> Result<BrowseDto, String> {
    let env = load_or_register_env().await?;
    if need_panel {
        let env_p = env.clone();
        let (p_res, f_res) = tokio::join!(
            discover::fetch_browse_panel(&env_p),
            discover::fetch_browse(&filters, offset, session_id, &env)
        );
        Ok(BrowseDto {
            panel: Some(p_res.map_err(|e| format!("加载筛选面板失败: {e}"))?),
            page: f_res.map_err(|e| format!("加载片库失败: {e}"))?,
        })
    } else {
        let page = discover::fetch_browse(&filters, offset, session_id, &env)
            .await
            .map_err(|e| format!("加载片库失败: {e}"))?;
        Ok(BrowseDto { panel: None, page })
    }
}

pub async fn fetch_rank(
    selected: &str,
    sub: &str,
    offset: i64,
    session_id: &str,
    rank_version: &str,
) -> Result<RankPage, String> {
    let env = load_or_register_env().await?;
    let req = RankReq {
        selected,
        sub,
        panel: None,
        background: None,
        offset,
        session_id,
        rank_version,
    };
    rank::fetch_rank_ex(req, &env)
        .await
        .map_err(|e| format!("加载榜单失败: {e}"))
}

pub async fn search_series(
    query: &str,
    offset: i64,
    search_id: &str,
) -> Result<SearchPage, String> {
    let env = load_or_register_env().await?;
    search::search_series(query, offset, search_id, &env)
        .await
        .map_err(|e| format!("搜索失败: {e}"))
}

pub async fn fetch_detail(series_id: &str) -> Result<SeriesDetailDto, String> {
    let env = load_or_register_env().await?;
    let detail = detail::fetch_series_detail(series_id, false, Default::default(), &env)
        .await
        .map_err(|e| format!("加载剧集详情失败: {e}"))?;
    let ep_list = match detail.episodes {
        Some(list) if !list.episodes.is_empty() => list,
        _ => detail::fetch_episode_list(series_id, DetailRequestPolicy::default(), &env)
            .await
            .map_err(|e| format!("加载选集列表失败: {e}"))?,
    };
    Ok(SeriesDetailDto {
        meta: detail.metadata,
        episodes: ep_list.episodes,
        followed_cnt: ep_list.followed_cnt,
        content_type: ep_list.content_type,
    })
}

async fn resolve_play_info(
    vid: &str,
    definition: Option<u32>,
    env: &ApiEnv,
) -> Result<PlayInfo, String> {
    let cap = DecoderCapability::full();
    if let Some(hit) = play_url::cached_play(vid, definition, cap) {
        return Ok(hit);
    }

    let ct = play_url::feed_content_type(vid).unwrap_or(1);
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

    let alt_ct = if ct == 1004 { 1 } else { 1004 };
    let policy = ModelRequestPolicy {
        scoped_batch: false,
        grouped_ids: true,
        ..Default::default()
    };
    let _ = play_url::fetch_play_scene(
        &[(alt_ct, vid.to_string())],
        PlayerModelScene::Player,
        None,
        cap,
        policy,
        env,
    )
    .await;
    play_url::cached_play(vid, definition, cap)
        .ok_or_else(|| format!("暂无法获取播放地址 (vid={vid})"))
}

pub async fn prepare_stream(
    vid: &str,
    definition: Option<u32>,
) -> Result<PreparedStreamDto, String> {
    let cache_key = format!("{vid}_{}", definition.unwrap_or(0));
    if let Some((url, def, codec)) = stream_proxy::lookup_registered(&cache_key).await {
        return Ok(PreparedStreamDto {
            url,
            definition: def,
            codec,
            available_definitions: vec![1080, 720, 540, 480],
        });
    }

    let env = load_or_register_env().await?;
    let info = resolve_play_info(vid, definition, &env).await?;
    let mut defs: Vec<u32> = info.definitions.iter().map(|d| d.value).collect();
    defs.sort_unstable();
    defs.dedup();
    defs.reverse();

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

    let url = stream_proxy::register_stream(
        cache_key,
        info.definition,
        info.codec.clone(),
        http_client().clone(),
        info.url,
        key,
    )
    .await?;

    Ok(PreparedStreamDto {
        url,
        definition: info.definition,
        codec: info.codec,
        available_definitions: defs,
    })
}
