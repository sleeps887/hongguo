//! 跨平台官方接口服务层（封装 hongguo-signer + hongguo-api + decrypt + stream_proxy）。

use crate::{decrypt, stream_proxy};
use hongguo_api::client::ApiEnv;
use hongguo_api::danmaku::{self, CommentPage, Danmaku, SeriesReviewPage};
use hongguo_api::detail::{self, RelatedSeries, SeriesMeta};
use hongguo_api::discover::{self, BrowseFilters, FeedPage, SelectorRow};
use hongguo_api::interact;
use hongguo_api::login::{self, LoginOutcome, MfaFlow, PassportUser, UpsmsState, qr};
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
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MEM_CACHE_TTL: Duration = Duration::from_secs(180);
const MEM_CACHE_MAX: usize = 32;

type TtlMap<V> = Mutex<HashMap<String, (Instant, V)>>;

fn recommend_cache() -> &'static TtlMap<FeedPage> {
    static C: OnceLock<TtlMap<FeedPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn browse_cache() -> &'static TtlMap<BrowseDto> {
    static C: OnceLock<TtlMap<BrowseDto>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn rank_cache() -> &'static TtlMap<RankPage> {
    static C: OnceLock<TtlMap<RankPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn detail_cache() -> &'static TtlMap<SeriesDetailDto> {
    static C: OnceLock<TtlMap<SeriesDetailDto>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn related_cache() -> &'static TtlMap<RelatedSeries> {
    static C: OnceLock<TtlMap<RelatedSeries>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn comments_cache() -> &'static TtlMap<CommentPage> {
    static C: OnceLock<TtlMap<CommentPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn reviews_cache() -> &'static TtlMap<SeriesReviewPage> {
    static C: OnceLock<TtlMap<SeriesReviewPage>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

fn danmaku_cache() -> &'static TtlMap<Vec<Danmaku>> {
    static C: OnceLock<TtlMap<Vec<Danmaku>>> = OnceLock::new();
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

pub fn start_warmup() {
    tauri::async_runtime::spawn(async {
        let _ = crate::stream_proxy::proxy_origin().await;
        if let Ok(env) = load_or_register_env().await {
            // App 启动第一时间抢跑「推荐(16)」首页并写入缓存，同时对首条做 Lazy-Drain 128KB 轻预热（不抢带宽）
            if let Ok(page) = recommend::fetch_recommend_feed("16", "", 0, &[], &env).await {
                if let Some(first) = page.items.first()
                    && !first.vid.is_empty()
                {
                    let vid = first.vid.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = prepare_stream(&vid, None, true).await;
                    });
                }
                cache_put(recommend_cache(), "16".to_string(), page);
            }
        }
    });
}

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
static API_ENV: OnceLock<tokio::sync::Mutex<Option<ApiEnv>>> = OnceLock::new();
static QR_ATTEMPT: OnceLock<tokio::sync::Mutex<Option<qr::Attempt>>> = OnceLock::new();
static MFA_FLOW: OnceLock<tokio::sync::Mutex<Option<MfaFlow>>> = OnceLock::new();
static SMS_CSRF: OnceLock<Mutex<String>> = OnceLock::new();

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAccount {
    pub cookies: String,
    #[serde(default)]
    pub x_tt_token: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mobile: String,
    #[serde(default)]
    pub avatar_url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatusDto {
    pub logged_in: bool,
    pub user_id: String,
    pub name: String,
    pub mobile: String,
    pub avatar_url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrStartDto {
    pub qrcode: String,
    pub index_url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QrPollDto {
    pub status: String,
    pub qrcode: Option<String>,
    pub index_url: Option<String>,
    pub account: Option<AccountStatusDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmsLoginResultDto {
    pub kind: String,
    pub account: Option<AccountStatusDto>,
    pub tips: Option<String>,
    pub channel_mobile: Option<String>,
    pub sms_content: Option<String>,
}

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

fn account_file_path() -> PathBuf {
    data_dir().join("account-session.json")
}

fn load_stored_account() -> Option<StoredAccount> {
    let raw = std::fs::read_to_string(account_file_path()).ok()?;
    let acc: StoredAccount = serde_json::from_str(&raw).ok()?;
    (!acc.cookies.trim().is_empty()).then_some(acc)
}

fn save_stored_account(acc: &StoredAccount) {
    if let Ok(json) = serde_json::to_string_pretty(acc) {
        let _ = std::fs::write(account_file_path(), json);
    }
}

fn clear_all_caches() {
    if let Ok(mut g) = recommend_cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = browse_cache().lock() {
        g.clear();
    }
    if let Ok(mut g) = rank_cache().lock() {
        g.clear();
    }
}

fn status_from_stored(acc: Option<&StoredAccount>) -> AccountStatusDto {
    match acc {
        Some(a) if !a.cookies.trim().is_empty() => AccountStatusDto {
            logged_in: true,
            user_id: a.user_id.clone(),
            name: if a.name.is_empty() {
                "红果用户".to_string()
            } else {
                a.name.clone()
            },
            mobile: a.mobile.clone(),
            avatar_url: a.avatar_url.clone(),
        },
        _ => AccountStatusDto {
            logged_in: false,
            user_id: String::new(),
            name: String::new(),
            mobile: String::new(),
            avatar_url: String::new(),
        },
    }
}

async fn apply_account_to_env(cookies: String, token: String, user: PassportUser) -> AccountStatusDto {
    let mut stored = StoredAccount {
        cookies: cookies.clone(),
        x_tt_token: token.clone(),
        user_id: user.user_id,
        name: user.name,
        mobile: user.mobile,
        avatar_url: user.avatar_url,
    };

    if let Ok(mut env) = load_or_register_env().await {
        env.cookie = Some(cookies.clone());
        env.x_tt_token = (!token.is_empty()).then_some(token.clone());
        if (stored.name.is_empty() || stored.avatar_url.is_empty())
            && let Ok(full) = login::user_info(&env).await
        {
            if !full.user_id.is_empty() {
                stored.user_id = full.user_id;
            }
            if !full.name.is_empty() {
                stored.name = full.name;
            }
            if !full.avatar_url.is_empty() {
                stored.avatar_url = full.avatar_url;
            }
            if !full.mobile.is_empty() {
                stored.mobile = full.mobile;
            }
        }
        let slot = API_ENV.get_or_init(|| tokio::sync::Mutex::new(None));
        *slot.lock().await = Some(env);
    }

    save_stored_account(&stored);
    clear_all_caches();
    status_from_stored(Some(&stored))
}

pub fn get_account_status() -> AccountStatusDto {
    status_from_stored(load_stored_account().as_ref())
}

pub async fn logout_account() -> AccountStatusDto {
    let _ = std::fs::remove_file(account_file_path());
    if let Some(slot) = API_ENV.get() {
        let mut guard = slot.lock().await;
        if let Some(env) = guard.as_mut() {
            env.cookie = None;
            env.x_tt_token = None;
        }
    }
    clear_all_caches();
    status_from_stored(None)
}

pub async fn qr_login_start() -> Result<QrStartDto, String> {
    let (attempt, image) = qr::Attempt::start(&ProxyConfig::default())
        .await
        .map_err(|e| format!("获取二维码失败: {e}"))?;
    let index_url = attempt.index_url().to_string();
    let slot = QR_ATTEMPT.get_or_init(|| tokio::sync::Mutex::new(None));
    *slot.lock().await = Some(attempt);
    Ok(QrStartDto {
        qrcode: image,
        index_url,
    })
}

pub async fn qr_login_poll() -> Result<QrPollDto, String> {
    let slot = QR_ATTEMPT.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut guard = slot.lock().await;
    let Some(attempt) = guard.as_mut() else {
        return Ok(QrPollDto {
            status: "expired".into(),
            qrcode: None,
            index_url: None,
            account: None,
        });
    };
    let st = attempt
        .poll()
        .await
        .map_err(|e| format!("查询扫码状态失败: {e}"))?;
    match st {
        qr::Status::Waiting => Ok(QrPollDto {
            status: "waiting".into(),
            qrcode: None,
            index_url: None,
            account: None,
        }),
        qr::Status::Scanned => Ok(QrPollDto {
            status: "scanned".into(),
            qrcode: None,
            index_url: None,
            account: None,
        }),
        qr::Status::Cancelled => {
            *guard = None;
            Ok(QrPollDto {
                status: "cancelled".into(),
                qrcode: None,
                index_url: None,
                account: None,
            })
        }
        qr::Status::Expired => {
            *guard = None;
            Ok(QrPollDto {
                status: "expired".into(),
                qrcode: None,
                index_url: None,
                account: None,
            })
        }
        qr::Status::Rotated(img) => Ok(QrPollDto {
            status: "rotated".into(),
            qrcode: Some(img),
            index_url: Some(attempt.index_url().to_string()),
            account: None,
        }),
        qr::Status::Confirmed { user, cookies } => {
            *guard = None;
            drop(guard);
            let acc = apply_account_to_env(cookies, String::new(), user).await;
            Ok(QrPollDto {
                status: "confirmed".into(),
                qrcode: None,
                index_url: None,
                account: Some(acc),
            })
        }
    }
}

pub async fn sms_send_code(mobile: &str) -> Result<String, String> {
    let clean: String = mobile.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean.len() != 11 {
        return Err("请输入 11 位中国大陆手机号".into());
    }
    let mut env = load_or_register_env().await?;
    env.cookie = None;
    let out = login::send_sms_code(&env, &clean)
        .await
        .map_err(|e| format!("{e}"))?;
    if !out.csrf_cookie.is_empty() {
        let lock = SMS_CSRF.get_or_init(|| Mutex::new(String::new()));
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = out.csrf_cookie;
    }
    Ok(out.message)
}

pub async fn sms_login(mobile: &str, code: &str) -> Result<SmsLoginResultDto, String> {
    let clean: String = mobile.chars().filter(|c| c.is_ascii_digit()).collect();
    let clean_code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean.len() != 11 || clean_code.len() < 4 {
        return Err("请输入正确的手机号与验证码".into());
    }
    let mut env = load_or_register_env().await?;
    let csrf = SMS_CSRF
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    env.cookie = (!csrf.is_empty()).then(|| format!("passport_csrf_token={csrf}"));

    match login::sms_login(&env, &clean, &clean_code, None)
        .await
        .map_err(|e| format!("{e}"))?
    {
        LoginOutcome::Success {
            cookies,
            user,
            token,
        } => {
            let acc = apply_account_to_env(cookies, token, user).await;
            Ok(SmsLoginResultDto {
                kind: "success".into(),
                account: Some(acc),
                tips: None,
                channel_mobile: None,
                sms_content: None,
            })
        }
        LoginOutcome::Mfa(ctx) => {
            let tips = if ctx.tips.is_empty() {
                "为保证帐号安全，请完成短信验证".into()
            } else {
                ctx.tips.clone()
            };
            let channel_mobile = ctx.channel_mobile.clone();
            let sms_content = ctx.sms_content.clone();
            let slot = MFA_FLOW.get_or_init(|| tokio::sync::Mutex::new(None));
            *slot.lock().await = Some(MfaFlow {
                ctx: *ctx,
                mobile: clean,
                code: clean_code,
            });
            Ok(SmsLoginResultDto {
                kind: "mfa".into(),
                account: None,
                tips: Some(tips),
                channel_mobile: Some(channel_mobile),
                sms_content: Some(sms_content),
            })
        }
    }
}

pub async fn sms_mfa_poll() -> Result<SmsLoginResultDto, String> {
    let slot = MFA_FLOW.get_or_init(|| tokio::sync::Mutex::new(None));
    let mut flow = {
        let g = slot.lock().await;
        match g.as_ref() {
            Some(f) => f.clone(),
            None => return Err("没有进行中的安全验证".into()),
        }
    };
    let mut env = load_or_register_env().await?;
    let csrf = SMS_CSRF
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    env.cookie = (!csrf.is_empty()).then(|| format!("passport_csrf_token={csrf}"));

    match login::upsms_verify(&flow.ctx, &env)
        .await
        .map_err(|e| format!("{e}"))?
    {
        UpsmsState::Waiting => Ok(SmsLoginResultDto {
            kind: "waiting".into(),
            account: None,
            tips: None,
            channel_mobile: Some(flow.ctx.channel_mobile),
            sms_content: Some(flow.ctx.sms_content),
        }),
        UpsmsState::Registered { mfa_token, .. } => {
            if !mfa_token.is_empty() {
                flow.ctx.mfa_token = mfa_token;
            }
            match login::mfa_relogin(&env, &flow.mobile, &flow.code, &flow.ctx)
                .await
                .map_err(|e| format!("{e}"))?
            {
                LoginOutcome::Success {
                    cookies,
                    user,
                    token,
                } => {
                    *slot.lock().await = None;
                    let acc = apply_account_to_env(cookies, token, user).await;
                    Ok(SmsLoginResultDto {
                        kind: "success".into(),
                        account: Some(acc),
                        tips: None,
                        channel_mobile: None,
                        sms_content: None,
                    })
                }
                LoginOutcome::Mfa(next_ctx) => {
                    let ch = next_ctx.channel_mobile.clone();
                    let sc = next_ctx.sms_content.clone();
                    *slot.lock().await = Some(MfaFlow {
                        ctx: *next_ctx,
                        mobile: flow.mobile,
                        code: flow.code,
                    });
                    Ok(SmsLoginResultDto {
                        kind: "waiting".into(),
                        account: None,
                        tips: Some("请继续等待短信验证通过".into()),
                        channel_mobile: Some(ch),
                        sms_content: Some(sc),
                    })
                }
            }
        }
    }
}

pub async fn sync_interact_like(vid: &str, series_id: &str, digg: bool) {
    if let Ok(env) = load_or_register_env().await
        && env.cookie.is_some()
    {
        let _ = interact::digg_video(vid, series_id, digg, &env).await;
    }
}

pub async fn sync_interact_collect(series_id: &str, collect: bool) {
    if let Ok(env) = load_or_register_env().await
        && env.cookie.is_some()
    {
        let _ = interact::collect_series(series_id, collect, &env).await;
    }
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

    let saved_acc = load_stored_account();
    let acc_cookie = saved_acc.as_ref().map(|a| a.cookies.clone());
    let acc_token = saved_acc
        .as_ref()
        .and_then(|a| (!a.x_tt_token.is_empty()).then(|| a.x_tt_token.clone()));

    let path = data_dir().join("device-profile.json");
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(mut profile) = serde_json::from_str::<DeviceProfile>(&raw)
        && register::has_registered_ids(&profile)
    {
        align_app_version(&mut profile);
        let env = ApiEnv {
            proxy: ProxyConfig::default(),
            device: profile,
            cookie: acc_cookie,
            x_tt_token: acc_token,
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
        cookie: acc_cookie,
        x_tt_token: acc_token,
    };
    *guard = Some(env.clone());
    Ok(env)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseDto {
    pub panel: Option<Vec<SelectorRow>>,
    pub page: FeedPage,
}

#[derive(Debug, Clone, Serialize)]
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

pub async fn fetch_recommend(
    tab: &str,
    session_id: &str,
    offset: i64,
    bypass_cache: bool,
    filter_ids: &[String],
) -> Result<FeedPage, String> {
    let ck = (!bypass_cache && offset == 0 && session_id.is_empty())
        .then(|| tab.to_string());
    if let Some(ref k) = ck
        && let Some(hit) = cache_get(recommend_cache(), k)
    {
        return Ok(hit);
    }
    let env = load_or_register_env().await?;
    let page = recommend::fetch_recommend_feed(tab, session_id, offset, filter_ids, &env)
        .await
        .map_err(|e| format!("加载推荐失败: {e}"))?;
    if let Some(k) = ck {
        cache_put(recommend_cache(), k, page.clone());
    }
    Ok(page)
}

pub async fn fetch_browse(
    need_panel: bool,
    filters: BrowseFilters,
    offset: i64,
    session_id: &str,
) -> Result<BrowseDto, String> {
    let ck = (offset == 0 && session_id.is_empty()).then(|| {
        format!(
            "{}|{}|{}|{}|{}",
            need_panel as u8, filters.genre, filters.theme, filters.sort, filters.gender
        )
    });
    if let Some(ref k) = ck
        && let Some(hit) = cache_get(browse_cache(), k)
    {
        return Ok(hit);
    }
    let env = load_or_register_env().await?;
    let dto = if need_panel {
        let env_p = env.clone();
        let (p_res, f_res) = tokio::join!(
            discover::fetch_browse_panel(&env_p),
            discover::fetch_browse(&filters, offset, session_id, &env)
        );
        BrowseDto {
            panel: Some(p_res.map_err(|e| format!("加载筛选面板失败: {e}"))?),
            page: f_res.map_err(|e| format!("加载片库失败: {e}"))?,
        }
    } else {
        let page = discover::fetch_browse(&filters, offset, session_id, &env)
            .await
            .map_err(|e| format!("加载片库失败: {e}"))?;
        BrowseDto { panel: None, page }
    };
    if let Some(k) = ck {
        cache_put(browse_cache(), k, dto.clone());
    }
    Ok(dto)
}

pub async fn fetch_rank(
    selected: &str,
    sub: &str,
    offset: i64,
    session_id: &str,
    rank_version: &str,
) -> Result<RankPage, String> {
    let ck = (offset == 0 && session_id.is_empty()).then(|| format!("{selected}|{sub}"));
    if let Some(ref k) = ck
        && let Some(hit) = cache_get(rank_cache(), k)
    {
        return Ok(hit);
    }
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
    let page = rank::fetch_rank_ex(req, &env)
        .await
        .map_err(|e| format!("加载榜单失败: {e}"))?;
    if let Some(k) = ck {
        cache_put(rank_cache(), k, page.clone());
    }
    Ok(page)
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
    if let Some(hit) = cache_get(detail_cache(), series_id) {
        return Ok(hit);
    }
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
    let dto = SeriesDetailDto {
        meta: detail.metadata,
        episodes: ep_list.episodes,
        followed_cnt: ep_list.followed_cnt,
        content_type: ep_list.content_type,
    };
    cache_put(detail_cache(), series_id.to_string(), dto.clone());
    Ok(dto)
}

pub async fn fetch_related_series(series_id: &str) -> Result<RelatedSeries, String> {
    if let Some(hit) = cache_get(related_cache(), series_id) {
        return Ok(hit);
    }
    let env = load_or_register_env().await?;
    let rel = detail::fetch_related_series(series_id, &env)
        .await
        .map_err(|e| format!("加载相关系列失败: {e}"))?;
    cache_put(related_cache(), series_id.to_string(), rel.clone());
    Ok(rel)
}

pub async fn fetch_episode_comments(
    vid: &str,
    series_id: &str,
    cursor: &str,
) -> Result<CommentPage, String> {
    if cursor.is_empty()
        && let Some(hit) = cache_get(comments_cache(), vid)
    {
        return Ok(hit);
    }
    let env = load_or_register_env().await?;
    let page = danmaku::fetch_comments_page(vid, series_id, cursor, &env)
        .await
        .map_err(|e| format!("加载评论失败: {e}"))?;
    if cursor.is_empty() {
        cache_put(comments_cache(), vid.to_string(), page.clone());
    }
    Ok(page)
}

pub async fn fetch_series_reviews(
    series_id: &str,
    cursor: &str,
) -> Result<SeriesReviewPage, String> {
    if cursor.is_empty()
        && let Some(hit) = cache_get(reviews_cache(), series_id)
    {
        return Ok(hit);
    }
    let env = load_or_register_env().await?;
    let page = danmaku::fetch_series_comments_page(series_id, cursor, &env)
        .await
        .map_err(|e| format!("加载剧评失败: {e}"))?;
    if cursor.is_empty() {
        cache_put(reviews_cache(), series_id.to_string(), page.clone());
    }
    Ok(page)
}

pub async fn fetch_comment_replies(
    mode: &str,
    vid: &str,
    series_id: &str,
    comment_id: &str,
    cursor: &str,
) -> Result<danmaku::ReplyPage, String> {
    let env = load_or_register_env().await?;
    if mode == "episode" && !vid.is_empty() {
        danmaku::fetch_comment_replies(vid, series_id, comment_id, cursor, &env)
            .await
            .map_err(|e| format!("加载回复失败: {e}"))
    } else {
        danmaku::fetch_review_replies(series_id, comment_id, cursor, &env)
            .await
            .map_err(|e| format!("加载回复失败: {e}"))
    }
}

pub async fn fetch_danmaku(
    vid: &str,
    series_id: &str,
    duration_ms: u64,
) -> Result<Vec<Danmaku>, String> {
    if let Some(hit) = cache_get(danmaku_cache(), vid) {
        return Ok(hit);
    }
    let env = load_or_register_env().await?;
    let mut all = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut start_ms = 0u64;
    let mut cursor = String::new();
    for _ in 0..2 {
        let page = danmaku::fetch_danmaku_window_page(
            vid,
            series_id,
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
    cache_put(danmaku_cache(), vid.to_string(), all.clone());
    Ok(all)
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
    lazy: bool,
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
        lazy,
    )
    .await?;

    Ok(PreparedStreamDto {
        url,
        definition: info.definition,
        codec: info.codec,
        available_definitions: defs,
    })
}
