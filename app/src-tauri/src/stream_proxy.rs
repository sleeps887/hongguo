//! 跨平台本地 HTTP/1.1 Keep-Alive Range 流式解密代理（适配 Windows WebView2 / Android WebView / iOS WKWebView）。

use crate::decrypt::StreamIndex;
use base64::Engine;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, OnceCell};

const INITIAL_HEAD_BYTES: usize = 128 * 1024;
const MAX_SESSIONS: usize = 4;
const MAX_COVER_CACHE: usize = 128;

const CORS_HEADERS: &str = "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: Range, Content-Type\r\nAccess-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n";

struct ProgressiveBuf {
    data: RwLock<Vec<u8>>,
    done: std::sync::atomic::AtomicBool,
    failed: std::sync::atomic::AtomicBool,
    cancelled: std::sync::atomic::AtomicBool,
    started: std::sync::atomic::AtomicBool,
    start_notify: Notify,
    notify: Notify,
}

impl ProgressiveBuf {
    fn ensure_started(&self) {
        if !self.started.swap(true, Ordering::AcqRel) {
            self.start_notify.notify_waiters();
        }
    }
}

struct StreamSession {
    cdn_url: String,
    total_len: u64,
    buf: Arc<ProgressiveBuf>,
    index: Option<Arc<StreamIndex>>,
    client: reqwest::Client,
}

impl Drop for StreamSession {
    fn drop(&mut self) {
        self.buf.cancelled.store(true, Ordering::Release);
        self.buf.start_notify.notify_waiters();
        self.buf.notify.notify_waiters();
    }
}

type CoverCache = Arc<Mutex<HashMap<String, (String, Vec<u8>)>>>;

struct ProxyServer {
    port: u16,
    sessions: Arc<Mutex<HashMap<u64, Arc<StreamSession>>>>,
    key_index: Mutex<HashMap<String, (u64, u32, String)>>,
    next_id: AtomicU64,
}

fn cover_http_client() -> reqwest::Client {
    let builder = reqwest::Client::builder()
        .tcp_nodelay(true)
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(5))
        .user_agent(hongguo_signer::video_ua());
    #[cfg(target_os = "android")]
    let builder = match hongguo_common::utils::tls::webpki_tls_config() {
        Ok(cfg) => builder.use_preconfigured_tls(cfg),
        Err(_) => builder,
    };
    builder.build().expect("cover http client")
}

pub async fn proxy_origin() -> String {
    format!("http://127.0.0.1:{}", server().await.port)
}

async fn server() -> &'static ProxyServer {
    static SERVER: OnceCell<ProxyServer> = OnceCell::const_new();
    SERVER
        .get_or_init(|| async {
            let sessions: Arc<Mutex<HashMap<u64, Arc<StreamSession>>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let sessions_bg = sessions.clone();
            let covers: CoverCache = Arc::new(Mutex::new(HashMap::new()));
            let http = Arc::new(cover_http_client());
            let listener = TcpListener::bind("127.0.0.1:0")
                .await
                .expect("bind local stream proxy");
            let port = listener.local_addr().expect("local addr").port();
            tokio::spawn(async move {
                loop {
                    let Ok((socket, _)) = listener.accept().await else {
                        continue;
                    };
                    let _ = socket.set_nodelay(true);
                    let map = sessions_bg.clone();
                    let cov = covers.clone();
                    let cli = http.clone();
                    tokio::spawn(async move {
                        let _ = handle_conn(socket, map, cov, cli).await;
                    });
                }
            });
            ProxyServer {
                port,
                sessions,
                key_index: Mutex::new(HashMap::new()),
                next_id: AtomicU64::new(1),
            }
        })
        .await
}

pub async fn lookup_registered(cache_key: &str) -> Option<(String, u32, String)> {
    let srv = server().await;
    let entry = srv
        .key_index
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(cache_key)
        .cloned()?;
    let alive = srv
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&entry.0);
    alive.then(|| {
        (
            format!("http://127.0.0.1:{}/s/{}.mp4", srv.port, entry.0),
            entry.1,
            entry.2,
        )
    })
}

fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total) = header.rsplit_once('/')?;
    total.trim().parse::<u64>().ok()
}

pub async fn register_stream(
    cache_key: String,
    definition: u32,
    codec: String,
    client: reqwest::Client,
    cdn_url: String,
    key: Option<[u8; 16]>,
    lazy: bool,
) -> Result<String, String> {
    if let Some((url, _, _)) = lookup_registered(&cache_key).await {
        return Ok(url);
    }

    let srv = server().await;
    let mut resp = client
        .get(&cdn_url)
        .timeout(Duration::from_secs(90))
        .send()
        .await
        .map_err(|e| format!("连接视频流失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("视频流状态异常: {e}"))?;

    let total_len = resp
        .content_length()
        .or_else(|| {
            resp.headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total)
        })
        .ok_or_else(|| "无法获取视频总长度".to_string())?;

    let mut prefix = Vec::with_capacity(INITIAL_HEAD_BYTES.min(total_len as usize) + 32 * 1024);
    let mut stream_eof = false;
    let mut target_prefix = INITIAL_HEAD_BYTES.min(total_len as usize);
    let mut moov_checked = false;

    while prefix.len() < target_prefix {
        match tokio::time::timeout(Duration::from_secs(12), resp.chunk()).await {
            Ok(Ok(Some(chunk))) => {
                prefix.extend_from_slice(&chunk);
                if !moov_checked
                    && let Some(moov_end) = StreamIndex::find_moov_end(&prefix)
                {
                    moov_checked = true;
                    let needed = (moov_end + 64 * 1024).min(total_len as usize);
                    if needed > target_prefix {
                        target_prefix = needed;
                    }
                }
            }
            Ok(Ok(None)) => {
                stream_eof = true;
                break;
            }
            Ok(Err(e)) => return Err(format!("读取流头部失败: {e}")),
            Err(_) => return Err("读取流头部超时".to_string()),
        }
    }

    let index = if let Some(k) = key {
        let idx = Arc::new(StreamIndex::from_prefix(&prefix, k)?);
        idx.decrypt_range(0, &mut prefix);
        Some(idx)
    } else {
        None
    };

    let already_done = stream_eof || (prefix.len() as u64) >= total_len;
    let initial_len = prefix.len() as u64;
    let mut backing = Vec::with_capacity((total_len as usize).min(32 * 1024 * 1024));
    backing.extend_from_slice(&prefix);

    let buf = Arc::new(ProgressiveBuf {
        data: RwLock::new(backing),
        done: std::sync::atomic::AtomicBool::new(already_done),
        failed: std::sync::atomic::AtomicBool::new(false),
        cancelled: std::sync::atomic::AtomicBool::new(false),
        started: std::sync::atomic::AtomicBool::new(!lazy),
        start_notify: Notify::new(),
        notify: Notify::new(),
    });

    if !already_done {
        let bg_buf = buf.clone();
        let bg_index = index.clone();
        let bg_client = client.clone();
        let bg_url = cdn_url.clone();
        tokio::spawn(async move {
            let mut cursor = initial_len;
            if lazy {
                // 懒下载模式：预热完 128KB 头部后暂停，绝不偷跑整集抢当前播放带宽；
                // 等播放器真正发起 GET 请求时由 ensure_started() 0ms 唤醒继续拉剩余字节。
                drop(resp);
                while !bg_buf.started.load(Ordering::Acquire) {
                    if bg_buf.cancelled.load(Ordering::Acquire) {
                        return;
                    }
                    bg_buf.start_notify.notified().await;
                }
                if bg_buf.cancelled.load(Ordering::Acquire) {
                    return;
                }
                let Ok(mut r2) = bg_client
                    .get(&bg_url)
                    .header(reqwest::header::RANGE, format!("bytes={cursor}-"))
                    .timeout(Duration::from_secs(90))
                    .send()
                    .await
                else {
                    bg_buf.failed.store(true, Ordering::Release);
                    bg_buf.notify.notify_waiters();
                    return;
                };
                while cursor < total_len {
                    if bg_buf.cancelled.load(Ordering::Acquire) {
                        return;
                    }
                    match r2.chunk().await {
                        Ok(Some(chunk)) if !chunk.is_empty() => {
                            if bg_buf.cancelled.load(Ordering::Acquire) {
                                return;
                            }
                            let remain = (total_len - cursor) as usize;
                            let take = chunk.len().min(remain);
                            let mut decrypted = chunk[..take].to_vec();
                            if let Some(ref idx) = bg_index {
                                idx.decrypt_range(cursor, &mut decrypted);
                            }
                            {
                                let mut guard = bg_buf.data.write().unwrap_or_else(|e| e.into_inner());
                                guard.extend_from_slice(&decrypted);
                            }
                            cursor += take as u64;
                            bg_buf.notify.notify_waiters();
                        }
                        Ok(Some(_)) => continue,
                        _ => break,
                    }
                }
            } else {
                while cursor < total_len {
                    if bg_buf.cancelled.load(Ordering::Acquire) {
                        return;
                    }
                    match resp.chunk().await {
                        Ok(Some(chunk)) if !chunk.is_empty() => {
                            if bg_buf.cancelled.load(Ordering::Acquire) {
                                return;
                            }
                            let remain = (total_len - cursor) as usize;
                            let take = chunk.len().min(remain);
                            let mut decrypted = chunk[..take].to_vec();
                            if let Some(ref idx) = bg_index {
                                idx.decrypt_range(cursor, &mut decrypted);
                            }
                            {
                                let mut guard = bg_buf.data.write().unwrap_or_else(|e| e.into_inner());
                                guard.extend_from_slice(&decrypted);
                            }
                            cursor += take as u64;
                            bg_buf.notify.notify_waiters();
                        }
                        Ok(Some(_)) => continue,
                        _ => break,
                    }
                }
            }
            if cursor >= total_len {
                bg_buf.done.store(true, Ordering::Release);
            } else {
                bg_buf.failed.store(true, Ordering::Release);
            }
            bg_buf.notify.notify_waiters();
        });
    }

    let id = srv.next_id.fetch_add(1, Ordering::Relaxed);
    let session = Arc::new(StreamSession {
        cdn_url,
        total_len,
        buf,
        index,
        client,
    });
    {
        let mut map = srv.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= MAX_SESSIONS
            && let Some(oldest) = map.keys().copied().min()
        {
            map.remove(&oldest);
        }
        map.insert(id, session);
    }
    {
        let mut ki = srv.key_index.lock().unwrap_or_else(|e| e.into_inner());
        if ki.len() >= MAX_SESSIONS * 2 {
            let live = srv.sessions.lock().unwrap_or_else(|e| e.into_inner());
            ki.retain(|_, (sid, _, _)| live.contains_key(sid));
        }
        ki.insert(cache_key, (id, definition, codec));
    }

    Ok(format!("http://127.0.0.1:{}/s/{id}.mp4", srv.port))
}

fn parse_range_header(line: &str, total: u64) -> Option<(u64, u64)> {
    let spec = line.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (a, b) = first.split_once('-')?;
    if a.is_empty() {
        let suffix: u64 = b.parse().ok()?;
        if suffix == 0 || total == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = a.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if b.is_empty() {
        total - 1
    } else {
        b.parse::<u64>().ok()?.min(total - 1)
    };
    (start <= end).then_some((start, end))
}

async fn handle_conn(
    mut stream: TcpStream,
    sessions: Arc<Mutex<HashMap<u64, Arc<StreamSession>>>>,
    covers: CoverCache,
    http: Arc<reqwest::Client>,
) -> std::io::Result<()> {
    let mut req_buf = vec![0u8; 8192];
    loop {
        let mut filled = 0usize;
        let header_end = loop {
            if filled >= req_buf.len() {
                return Ok(());
            }
            let n = stream.read(&mut req_buf[filled..]).await?;
            if n == 0 {
                return Ok(());
            }
            filled += n;
            if let Some(pos) = req_buf[..filled].windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };

        let text = String::from_utf8_lossy(&req_buf[..header_end]);
        let mut lines = text.lines();
        let Some(first_line) = lines.next() else {
            return Ok(());
        };
        let mut parts = first_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("");

        let mut range_hdr: Option<String> = None;
        let mut want_close = false;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("range") {
                    range_hdr = Some(v.trim().to_string());
                } else if k.eq_ignore_ascii_case("connection")
                    && v.to_ascii_lowercase().contains("close")
                {
                    want_close = true;
                }
            }
        }
        let conn_hdr = if want_close { "close" } else { "keep-alive" };

        if method.eq_ignore_ascii_case("OPTIONS") {
            let resp = format!(
                "HTTP/1.1 204 No Content\r\n{CORS_HEADERS}Content-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            stream.write_all(resp.as_bytes()).await?;
            if want_close {
                return Ok(());
            }
            continue;
        }

        if let Some(b64) = path.strip_prefix("/cover?u=") {
            let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(b64.as_bytes())
                .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(b64.as_bytes()))
                .ok()
                .and_then(|v| String::from_utf8(v).ok())
                .filter(|u| u.starts_with("https://") || u.starts_with("http://"));

            let Some(target_url) = decoded else {
                let resp = format!(
                    "HTTP/1.1 400 Bad Request\r\n{CORS_HEADERS}Content-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
                );
                stream.write_all(resp.as_bytes()).await?;
                if want_close {
                    return Ok(());
                }
                continue;
            };

            let cached = covers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&target_url)
                .cloned();

            let result = if let Some(hit) = cached {
                Some(hit)
            } else {
                match http.get(&target_url).send().await {
                    Ok(r) if r.status().is_success() => {
                        let ct = r
                            .headers()
                            .get(reqwest::header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("application/octet-stream")
                            .to_string();
                        match r.bytes().await {
                            Ok(bytes) if !bytes.is_empty() && bytes.len() <= 4 * 1024 * 1024 => {
                                let v = bytes.to_vec();
                                let mut g = covers.lock().unwrap_or_else(|e| e.into_inner());
                                if g.len() >= MAX_COVER_CACHE {
                                    g.clear();
                                }
                                g.insert(target_url.clone(), (ct.clone(), v.clone()));
                                Some((ct, v))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            };

            if let Some((ct, body)) = result {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\n{CORS_HEADERS}Content-Type: {ct}\r\nCache-Control: public, max-age=86400\r\nContent-Length: {}\r\nConnection: {conn_hdr}\r\n\r\n",
                    body.len()
                );
                stream.write_all(hdr.as_bytes()).await?;
                stream.write_all(&body).await?;
            } else {
                let resp = format!(
                    "HTTP/1.1 502 Bad Gateway\r\n{CORS_HEADERS}Content-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
                );
                stream.write_all(resp.as_bytes()).await?;
            }
            if want_close {
                return Ok(());
            }
            continue;
        }

        let id: Option<u64> = path
            .strip_prefix("/s/")
            .and_then(|s| s.strip_suffix(".mp4"))
            .and_then(|s| s.parse().ok());
        let session = id.and_then(|id| {
            sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&id)
                .cloned()
        });

        let Some(session) = session else {
            let resp = format!(
                "HTTP/1.1 404 Not Found\r\n{CORS_HEADERS}Content-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            stream.write_all(resp.as_bytes()).await?;
            if want_close {
                return Ok(());
            }
            continue;
        };

        let total = session.total_len;
        if method.eq_ignore_ascii_case("HEAD") {
            let resp = format!(
                "HTTP/1.1 200 OK\r\n{CORS_HEADERS}Content-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: {conn_hdr}\r\n\r\n"
            );
            stream.write_all(resp.as_bytes()).await?;
            if want_close {
                return Ok(());
            }
            continue;
        }
        // 播放器真正发起 GET 取流时唤醒懒下载会话
        session.buf.ensure_started();

        let (is_partial, start, end) = match range_hdr.as_deref() {
            Some(r) => match parse_range_header(r, total) {
                Some((s, e)) => (true, s, e),
                None => {
                    let resp = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\n{CORS_HEADERS}Content-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
                    );
                    stream.write_all(resp.as_bytes()).await?;
                    if want_close {
                        return Ok(());
                    }
                    continue;
                }
            },
            None => (false, 0, total.saturating_sub(1)),
        };

        let content_len = end - start + 1;
        let header = if is_partial {
            format!(
                "HTTP/1.1 206 Partial Content\r\n{CORS_HEADERS}Content-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {content_len}\r\nConnection: {conn_hdr}\r\n\r\n"
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\n{CORS_HEADERS}Content-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Length: {content_len}\r\nConnection: {conn_hdr}\r\n\r\n"
            )
        };
        stream.write_all(header.as_bytes()).await?;

        let current_avail = session.buf.data.read().unwrap_or_else(|e| e.into_inner()).len() as u64;
        let is_far_seek = start > current_avail + 2 * 1024 * 1024
            || session.buf.failed.load(Ordering::Acquire);

        if is_far_seek {
            let mut cursor = start;
            let Ok(mut resp) = session
                .client
                .get(&session.cdn_url)
                .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                .timeout(Duration::from_secs(60))
                .send()
                .await
            else {
                return Ok(());
            };
            while cursor <= end {
                let Ok(Some(chunk)) = resp.chunk().await else {
                    break;
                };
                if chunk.is_empty() {
                    continue;
                }
                let take = chunk.len().min((end - cursor + 1) as usize);
                let mut buf = chunk[..take].to_vec();
                if let Some(ref idx) = session.index {
                    idx.decrypt_range(cursor, &mut buf);
                }
                stream.write_all(&buf).await?;
                cursor += take as u64;
            }
        } else {
            let mut cursor = start;
            while cursor <= end {
                let slice_opt: Option<Vec<u8>> = {
                    let guard = session.buf.data.read().unwrap_or_else(|e| e.into_inner());
                    let avail = guard.len() as u64;
                    if cursor < avail {
                        let hi = (end + 1).min(avail) as usize;
                        let lo = cursor as usize;
                        let hi = hi.min(lo + 256 * 1024);
                        Some(guard[lo..hi].to_vec())
                    } else {
                        None
                    }
                };
                if let Some(chunk) = slice_opt {
                    stream.write_all(&chunk).await?;
                    cursor += chunk.len() as u64;
                } else if session.buf.done.load(Ordering::Acquire)
                    || session.buf.failed.load(Ordering::Acquire)
                {
                    break;
                } else {
                    session.buf.notify.notified().await;
                }
            }
        }

        if want_close {
            return Ok(());
        }
    }
}
