//! Pure-Rust native GPUI views for official Hongguo catalog:
//! - Multi-dimensional catalog browse (`landpage/v1/`)
//! - Official rankings (`bookmall/cell/change/v`)
//! - Full-site search (`search/tab/v`)
//! - Native series detail + episode picker + quality selector + direct AVPlayer playback

use super::{ACCENT, Home};
use crate::catalog::{self, DramaDetail};
use crate::library::{DramaFavorite, DramaHistory};
use crate::native::EmbeddedPlayer;
use gpui::{prelude::*, *};
use hongguo_api::danmaku::{CommentItem, CommentTagStat, Danmaku};
use hongguo_api::discover::{BrowseFilters, FeedItem, SelectorRow};
use hongguo_api::rank::{RankItem, RankTab};
use hongguo_api::search::SearchResult;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const ONLINE_BROWSE: usize = 3;
pub const ONLINE_RANK: usize = 4;
pub const ONLINE_SEARCH: usize = 5;
pub const ONLINE_FAVORITES: usize = 6;
pub const ONLINE_DISCOVER: usize = 7;
pub const ONLINE_HISTORY: usize = 8;

const DISCOVER_CHANNELS: [(&str, &str); 3] = [("16", "推荐"), ("36", "漫剧"), ("39", "真人剧")];

const QUALITIES: [(Option<u32>, &str); 5] = [
    (None, "自动(最高)"),
    (Some(1080), "1080p"),
    (Some(720), "720p"),
    (Some(540), "540p"),
    (Some(480), "480p"),
];

#[derive(Default)]
pub struct DiscoverState {
    pub channel_idx: usize,
    pub items: Vec<FeedItem>,
    pub current_idx: usize,
    pub next_offset: i64,
    pub has_more: bool,
    pub session_id: String,
    pub loading: bool,
    pub error: Option<String>,
    pub generation: usize,
    pub play_generation: usize,
    pub status: Option<String>,
    /// Inline side drawer on Discover page: `None` = closed, `Some(0)` = episodes, `Some(1)` = detail.
    pub drawer: Option<u8>,
    pub drawer_series_id: Option<String>,
    pub drawer_detail: Option<DramaDetail>,
    pub drawer_loading: bool,
    pub active_ep: Option<u32>,
    /// Feed-mode clean screen (`C` shortcut): hides bottom-left info overlay & danmaku.
    pub clean_screen: bool,
}

#[derive(Default)]
pub struct BrowseState {
    pub panel: Vec<SelectorRow>,
    pub panel_loaded: bool,
    pub filters_collapsed: bool,
    pub filters: BrowseFilters,
    pub items: Vec<FeedItem>,
    pub offset: i64,
    pub next_offset: i64,
    pub has_more: bool,
    pub session_id: String,
    pub loading: bool,
    pub error: Option<String>,
    pub generation: usize,
}

#[derive(Default)]
pub struct RankState {
    pub tabs: Vec<RankTab>,
    pub tab_idx: usize,
    pub sub_idx: usize,
    pub items: Vec<RankItem>,
    pub offset: i64,
    pub next_offset: i64,
    pub has_more: bool,
    pub session_id: String,
    pub rank_version: String,
    pub loading: bool,
    pub error: Option<String>,
    pub generation: usize,
}

#[derive(Default)]
pub struct SearchState {
    pub keyword: String,
    pub items: Vec<SearchResult>,
    pub offset: i64,
    pub next_offset: i64,
    pub has_more: bool,
    pub search_id: String,
    pub loading: bool,
    pub error: Option<String>,
    pub generation: usize,
}

pub struct DetailState {
    pub series_id: Option<String>,
    pub prefill_title: String,
    pub prefill_cover: String,
    pub detail: Option<DramaDetail>,
    pub loading: bool,
    pub error: Option<String>,
    pub generation: usize,
    pub active_ep: Option<u32>,
    pub active_vid: Option<String>,
    pub playing_status: Option<String>,
    pub quality: Option<u32>,
    pub theater: bool,
    pub auto_next: bool,
    pub gravity_mode: u8,
    pub play_generation: usize,
    // Custom player bar state
    pub controls_visible: bool,
    pub controls_hovered: bool,
    pub is_playing: bool,
    pub buffering: bool,
    pub seeking: bool,
    pub progress_hovered: bool,
    pub hover_ratio: Option<f32>,
    pub current_sec: f64,
    pub duration_sec: f64,
    pub playback_rate: f32,
    pub muted: bool,
    pub progress_bounds: Option<Bounds<Pixels>>,
    // Detail tab: 0 = episodes, 1 = series reviews
    pub detail_tab: usize,
    // Episode 50-item range tab index (0 => 1-50, 1 => 51-100, ...)
    pub ep_chunk: usize,
    // Theater right panel tab: 0 = episodes, 1 = episode comments
    pub theater_tab: usize,
    pub theater_panel_open: bool,
    // Danmaku state
    pub danmaku_enabled: bool,
    pub danmaku_items: Vec<Danmaku>,
    pub danmaku_cursor: usize,
    pub danmaku_last_ms: u64,
    pub danmaku_lane: usize,
    // Episode comments state
    pub ep_comments: Vec<CommentItem>,
    pub ep_comments_total: i64,
    pub ep_comments_cursor: String,
    pub ep_comments_has_more: bool,
    pub ep_comments_loading: bool,
    // Series reviews state
    pub reviews: Vec<CommentItem>,
    pub reviews_total: i64,
    pub reviews_score: String,
    pub reviews_score_cnt: i64,
    pub reviews_tags: Vec<CommentTagStat>,
    pub reviews_cursor: String,
    pub reviews_has_more: bool,
    pub reviews_loading: bool,
    // Local liked comment ids (session)
    pub liked_comments: HashSet<String>,
}

impl Default for DetailState {
    fn default() -> Self {
        Self {
            series_id: None,
            prefill_title: String::new(),
            prefill_cover: String::new(),
            detail: None,
            loading: false,
            error: None,
            generation: 0,
            active_ep: None,
            active_vid: None,
            playing_status: None,
            quality: None,
            theater: false,
            auto_next: true,
            gravity_mode: 0,
            play_generation: 0,
            controls_visible: true,
            controls_hovered: false,
            is_playing: false,
            buffering: false,
            seeking: false,
            progress_hovered: false,
            hover_ratio: None,
            current_sec: 0.0,
            duration_sec: 0.0,
            playback_rate: 1.0,
            muted: false,
            progress_bounds: None,
            detail_tab: 0,
            ep_chunk: 0,
            theater_tab: 0,
            theater_panel_open: true,
            danmaku_enabled: true,
            danmaku_items: Vec::new(),
            danmaku_cursor: 0,
            danmaku_last_ms: 0,
            danmaku_lane: 0,
            ep_comments: Vec::new(),
            ep_comments_total: 0,
            ep_comments_cursor: String::new(),
            ep_comments_has_more: false,
            ep_comments_loading: false,
            reviews: Vec::new(),
            reviews_total: 0,
            reviews_score: String::new(),
            reviews_score_cnt: 0,
            reviews_tags: Vec::new(),
            reviews_cursor: String::new(),
            reviews_has_more: false,
            reviews_loading: false,
            liked_comments: HashSet::new(),
        }
    }
}

#[derive(Default)]
pub struct OnlineState {
    pub discover: DiscoverState,
    pub browse: BrowseState,
    pub rank: RankState,
    pub search: SearchState,
    pub detail: DetailState,
    pub favorites: Vec<DramaFavorite>,
    pub history: Vec<DramaHistory>,
    pub covers: HashMap<String, Arc<Image>>,
}

impl Home {
    pub fn is_online_tab(&self) -> bool {
        matches!(
            self.tab,
            ONLINE_DISCOVER
                | ONLINE_BROWSE
                | ONLINE_RANK
                | ONLINE_SEARCH
                | ONLINE_FAVORITES
                | ONLINE_HISTORY
        )
    }

    pub fn reload_drama_history(&mut self, cx: &mut Context<Self>) {
        if let Ok(hist) = self.db.list_drama_history() {
            let urls: Vec<String> = hist
                .iter()
                .filter(|h| !h.cover.is_empty() && !self.online.covers.contains_key(&h.cover))
                .map(|h| h.cover.clone())
                .collect();
            self.online.history = hist;
            if !urls.is_empty() {
                cx.spawn(async move |this, cx| Self::fetch_covers_bg(this, urls, cx).await)
                    .detach();
            }
        }
    }

    fn record_discover_history(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self
            .online
            .discover
            .items
            .get(self.online.discover.current_idx)
            .cloned()
        else {
            return;
        };
        let ep = self.online.discover.active_ep.unwrap_or(1);
        let _ = self.db.record_drama_history(
            &item.series_id,
            &item.title,
            &item.cover,
            item.episode_cnt,
            ep,
            &item.vid,
        );
        self.reload_drama_history(cx);
    }

    pub fn toggle_drama_favorite_item(
        &mut self,
        sid: String,
        title: String,
        cover: String,
        ep_cnt: u32,
        cx: &mut Context<Self>,
    ) {
        if let Ok(now_fav) = self.db.toggle_drama_favorite(&sid, &title, &cover, ep_cnt) {
            self.reload_drama_favorites(cx);
            cx.background_executor()
                .spawn(async move { catalog::try_collect_series_remote(sid, now_fav) })
                .detach();
            cx.notify();
        }
    }

    pub fn load_discover(&mut self, reset: bool, cx: &mut Context<Self>) {
        if reset {
            self.embedded = None;
            self.online.discover.next_offset = 0;
            self.online.discover.session_id.clear();
            self.online.discover.items.clear();
            self.online.discover.current_idx = 0;
            self.online.discover.status = Some("正在加载推荐故事…".into());
        }
        self.online.discover.generation += 1;
        let gen_id = self.online.discover.generation;
        self.online.discover.loading = true;
        self.online.discover.error = None;
        let tab_code = DISCOVER_CHANNELS
            .get(self.online.discover.channel_idx)
            .map(|(c, _)| *c)
            .unwrap_or("16")
            .to_string();
        let offset = self.online.discover.next_offset;
        let session_id = self.online.discover.session_id.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::fetch_recommend(&tab_code, &session_id, offset) })
                .await;

            let urls: Vec<String> = this
                .update(cx, |app, cx| {
                    if app.online.discover.generation != gen_id {
                        return vec![];
                    }
                    app.online.discover.loading = false;
                    let mut to_fetch = vec![];
                    match res {
                        Ok(page) => {
                            for it in &page.items {
                                if !it.cover.is_empty() && !app.online.covers.contains_key(&it.cover)
                                {
                                    to_fetch.push(it.cover.clone());
                                }
                            }
                            let was_empty = app.online.discover.items.is_empty();
                            if reset {
                                app.online.discover.items = page.items;
                                app.online.discover.current_idx = 0;
                            } else {
                                app.online.discover.items.extend(page.items);
                            }
                            app.online.discover.next_offset = page.next_offset;
                            app.online.discover.has_more = page.has_more;
                            if !page.session_id.is_empty() {
                                app.online.discover.session_id = page.session_id;
                            }
                            if (reset || was_empty)
                                && !app.online.discover.items.is_empty()
                                && app.tab == ONLINE_DISCOVER
                                && app.online.detail.series_id.is_none()
                            {
                                app.play_discover_current(0, false, cx);
                            }
                            let prefetch_vids: Vec<String> = app
                                .online
                                .discover
                                .items
                                .iter()
                                .skip(app.online.discover.current_idx)
                                .take(6)
                                .filter(|it| !it.vid.is_empty())
                                .map(|it| it.vid.clone())
                                .collect();
                            if !prefetch_vids.is_empty() {
                                cx.background_executor()
                                    .spawn(async move {
                                        catalog::prefetch_series_models(prefetch_vids);
                                    })
                                    .detach();
                            }
                        }
                        Err(e) => {
                            app.online.discover.error = Some(e);
                            app.online.discover.status = None;
                        }
                    }
                    cx.notify();
                    to_fetch
                })
                .unwrap_or_default();

            Self::fetch_covers_bg(this, urls, cx).await;
        })
        .detach();
    }

    pub fn step_discover_story(&mut self, delta: i8, cx: &mut Context<Self>) {
        if self.tab != ONLINE_DISCOVER
            || self.online.detail.series_id.is_some()
            || self.online.discover.items.is_empty()
            || delta == 0
        {
            return;
        }
        let cur = self.online.discover.current_idx;
        let len = self.online.discover.items.len();
        let next = if delta > 0 {
            (cur + 1).min(len - 1)
        } else {
            cur.saturating_sub(1)
        };
        if next == cur {
            if delta > 0 && self.online.discover.has_more && !self.online.discover.loading {
                self.load_discover(false, cx);
            }
            return;
        }
        self.online.discover.current_idx = next;
        self.online.discover.active_ep = Some(1);
        if self.online.discover.drawer.is_some() {
            self.load_discover_drawer_detail(cx);
        }
        // Preload next batch when approaching end of feed
        if next + 3 >= len && self.online.discover.has_more && !self.online.discover.loading {
            self.load_discover(false, cx);
        }
        self.play_discover_current(delta, true, cx);
    }

    pub fn toggle_discover_drawer(&mut self, kind: u8, cx: &mut Context<Self>) {
        if self.online.discover.drawer == Some(kind) {
            self.online.discover.drawer = None;
        } else {
            self.online.discover.drawer = Some(kind);
            self.load_discover_drawer_detail(cx);
        }
        cx.notify();
    }

    fn load_discover_drawer_detail(&mut self, cx: &mut Context<Self>) {
        let Some(sid) = self
            .online
            .discover
            .items
            .get(self.online.discover.current_idx)
            .map(|it| it.series_id.clone())
        else {
            return;
        };
        if self.online.discover.drawer_series_id.as_deref() == Some(&sid)
            && self.online.discover.drawer_detail.is_some()
        {
            return;
        }
        self.online.discover.drawer_series_id = Some(sid.clone());
        self.online.discover.drawer_detail = None;
        self.online.discover.drawer_loading = true;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::fetch_detail(&sid) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.online.discover.drawer_series_id.as_deref()
                    != app
                        .online
                        .discover
                        .items
                        .get(app.online.discover.current_idx)
                        .map(|it| it.series_id.as_str())
                {
                    return;
                }
                app.online.discover.drawer_loading = false;
                if let Ok(d) = res {
                    app.online.discover.drawer_detail = Some(d);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn play_next_discover_episode(&mut self, cx: &mut Context<Self>) {
        if self.tab != ONLINE_DISCOVER || self.online.detail.series_id.is_some() {
            return;
        }
        let Some(item) = self
            .online
            .discover
            .items
            .get(self.online.discover.current_idx)
            .cloned()
        else {
            return;
        };
        let next_ep = self.online.discover.active_ep.unwrap_or(1) + 1;
        // Fast path: episodes already loaded for current series
        if self.online.discover.drawer_series_id.as_deref() == Some(item.series_id.as_str())
            && let Some(det) = &self.online.discover.drawer_detail
        {
            if let Some(ep) = det.episodes.episodes.iter().find(|e| e.vid_index == next_ep) {
                let vid = ep.vid.clone();
                self.play_discover_episode(next_ep, vid, cx);
            }
            return;
        }
        // Slow path: fetch series detail on background thread, then play next episode of this series
        let sid = item.series_id;
        let cur_idx = self.online.discover.current_idx;
        self.online.discover.status = Some(format!("正在连播第 {next_ep} 集…"));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::fetch_detail(&sid) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.tab != ONLINE_DISCOVER
                    || app.online.detail.series_id.is_some()
                    || app.online.discover.current_idx != cur_idx
                {
                    return;
                }
                if let Ok(det) = res {
                    let next_vid = det
                        .episodes
                        .episodes
                        .iter()
                        .find(|e| e.vid_index == next_ep)
                        .map(|e| e.vid.clone());
                    app.online.discover.drawer_series_id = Some(det.meta.series_id.clone());
                    app.online.discover.drawer_detail = Some(det);
                    if let Some(vid) = next_vid {
                        app.play_discover_episode(next_ep, vid, cx);
                        return;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn play_discover_episode(&mut self, ep_index: u32, vid: String, cx: &mut Context<Self>) {
        if let Some(emb) = &mut self.embedded {
            emb.pause();
            emb.clear_danmaku();
        }
        self.online.discover.active_ep = Some(ep_index);
        self.online.discover.play_generation += 1;
        let play_gen = self.online.discover.play_generation;
        self.online.discover.status = Some(format!("正在加载第 {ep_index} 集…"));
        let quality = self.online.detail.quality;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::prepare_episode_stream(&vid, quality) })
                .await;

            Self::apply_discover_stream(this, play_gen, Some(ep_index), res, cx);
        })
        .detach();
    }

    fn update_discover_story_overlay(&mut self) {
        let Some(emb) = &mut self.embedded else {
            return;
        };
        let Some(item) = self
            .online
            .discover
            .items
            .get(self.online.discover.current_idx)
        else {
            emb.clear_story_overlay();
            return;
        };
        let ep = self.online.discover.active_ep.unwrap_or(1);
        let heat = if !item.heat_text.is_empty() {
            format!(" · {}", item.heat_text)
        } else {
            String::new()
        };
        let ep_line = format!("第 {ep} 集 · 全 {} 集{heat}", item.episode_cnt);
        let tags_line = item
            .tags
            .iter()
            .take(5)
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join("  ");
        let collection_line = format!("  合集：{} · {} 集 ›  ", item.title, item.episode_cnt);
        emb.set_story_overlay(&ep_line, &item.title, &tags_line, &collection_line);
    }

    fn apply_discover_stream(
        this: WeakEntity<Self>,
        play_gen: usize,
        ep_label: Option<u32>,
        res: Result<catalog::PreparedStream, String>,
        cx: &mut AsyncApp,
    ) {
        let state = this
            .update(cx, |app, _| {
                if app.online.discover.play_generation != play_gen
                    || app.tab != ONLINE_DISCOVER
                    || app.online.detail.series_id.is_some()
                {
                    return None;
                }
                let right_w = if app.online.discover.drawer.is_some() {
                    404.0
                } else {
                    84.0
                };
                Some((
                    app.main_window,
                    app.sidebar_width(),
                    right_w,
                    app.embedded.is_some(),
                    app.online.detail.gravity_mode,
                ))
            })
            .ok()
            .flatten();
        let Some((wh, left, right_w, has_embedded, gravity_mode)) = state else {
            return;
        };

        match res {
            Ok(stream) => {
                if has_embedded {
                    let _ = this.update(cx, |app, cx| {
                        if app.online.discover.play_generation != play_gen
                            || app.tab != ONLINE_DISCOVER
                            || app.online.detail.series_id.is_some()
                        {
                            return;
                        }
                        if let Some(emb) = &mut app.embedded {
                            emb.sync_layout(left, 56.0, right_w, 52.0);
                            match emb.load_url(&stream.url) {
                                Ok(()) => {
                                    app.online.discover.status = Some(match ep_label {
                                        Some(ep) => format!("第 {ep} 集 · {}p · 原生流式硬解", stream.definition),
                                        None => format!("{}p · 原生流式硬解", stream.definition),
                                    });
                                    app.update_discover_story_overlay();
                                    app.record_discover_history(cx);
                                }
                                Err(e) => {
                                    app.online.discover.status = Some(format!("播放失败：{e}"));
                                }
                            }
                        }
                        cx.notify();
                    });
                } else {
                    // Attach AVPlayerView outside `this.update` to avoid nested Home entity borrow!
                    let attach_res = wh.update(cx, |_, window, _| {
                        EmbeddedPlayer::attach_url(
                            window,
                            left,
                            56.0,
                            right_w,
                            52.0,
                            &stream.url,
                        )
                    });
                    let _ = this.update(cx, |app, cx| {
                        if app.online.discover.play_generation != play_gen
                            || app.tab != ONLINE_DISCOVER
                            || app.online.detail.series_id.is_some()
                        {
                            return;
                        }
                        match attach_res {
                            Ok(Ok(mut emb)) => {
                                emb.set_gravity(gravity_mode);
                                emb.set_rate(app.online.detail.playback_rate);
                                emb.set_muted(app.online.detail.muted);
                                app.embedded = Some(emb);
                                app.online.detail.is_playing = true;
                                app.online.discover.status = Some(match ep_label {
                                    Some(ep) => format!("第 {ep} 集 · {}p · 原生流式硬解", stream.definition),
                                    None => format!("{}p · 原生流式硬解", stream.definition),
                                });
                                app.update_discover_story_overlay();
                                app.record_discover_history(cx);
                            }
                            Ok(Err(e)) => {
                                app.online.discover.status = Some(format!("播放失败：{e}"));
                            }
                            Err(_) => {
                                app.online.discover.status = Some("无法绑定主窗口".into());
                            }
                        }
                        cx.notify();
                    });
                }
            }
            Err(e) => {
                let _ = this.update(cx, |app, cx| {
                    if app.online.discover.play_generation == play_gen {
                        app.online.discover.status = Some(e);
                        cx.notify();
                    }
                });
            }
        }
    }

    pub fn play_discover_current(&mut self, direction: i8, debounce: bool, cx: &mut Context<Self>) {
        let Some(item) = self
            .online
            .discover
            .items
            .get(self.online.discover.current_idx)
            .cloned()
        else {
            return;
        };
        if let Some(emb) = &mut self.embedded {
            emb.pause();
            emb.clear_danmaku();
            if direction != 0 {
                emb.trigger_slide(direction);
            }
        }
        self.online.discover.play_generation += 1;
        let play_gen = self.online.discover.play_generation;
        self.online.discover.status = Some(format!("正在加载《{}》…", item.title));
        self.online.detail.danmaku_items.clear();
        self.online.detail.danmaku_cursor = 0;
        self.online.detail.danmaku_last_ms = 0;
        let next_vid = self
            .online
            .discover
            .items
            .get(self.online.discover.current_idx + 1)
            .map(|it| it.vid.clone())
            .filter(|v| !v.is_empty());
        let quality = self.online.detail.quality;
        cx.notify();

        let sid_dm = item.series_id.clone();
        let vid_dm = item.vid.clone();
        if !vid_dm.is_empty() {
            cx.spawn(async move |this, cx| {
                let dm_res = cx
                    .background_executor()
                    .spawn(async move { catalog::fetch_danmaku(&vid_dm, &sid_dm, 180_000) })
                    .await;
                if let Ok(items) = dm_res {
                    let _ = this.update(cx, |app, _| {
                        if app.online.discover.play_generation == play_gen {
                            app.online.detail.danmaku_items = items;
                            app.online.detail.danmaku_cursor = 0;
                        }
                    });
                }
            })
            .detach();
        }

        cx.spawn(async move |this, cx| {
            if debounce {
                Timer::after(std::time::Duration::from_millis(100)).await;
                let still = this
                    .update(cx, |app, _| app.online.discover.play_generation == play_gen)
                    .unwrap_or(false);
                if !still {
                    return;
                }
            }
            let sid = item.series_id.clone();
            let vid = item.vid.clone();
            let is_comic = item.content_type == 1004;
            let res = cx
                .background_executor()
                .spawn(async move {
                    // For comic series (ct=1004), fetch_detail first so real EpisodePlaybackMetadata
                    // is registered before play_url (avoids wasting 2.5s on a guaranteed 0B miss).
                    if is_comic
                        && let Ok(d) = catalog::fetch_detail(&sid)
                        && let Some(ep) = d.episodes.episodes.first()
                        && let Ok(stream) = catalog::prepare_episode_stream(&ep.vid, quality)
                    {
                        return Ok(stream);
                    }
                    if !vid.is_empty()
                        && let Ok(stream) = catalog::prepare_episode_stream(&vid, quality)
                    {
                        return Ok(stream);
                    }
                    let d = catalog::fetch_detail(&sid)?;
                    let real_vid = d
                        .episodes
                        .episodes
                        .first()
                        .map(|e| e.vid.clone())
                        .ok_or_else(|| "暂无可播放剧集".to_string())?;
                    catalog::prepare_episode_stream(&real_vid, quality)
                })
                .await;

            // Silently pre-warm next story's stream in background if user stayed on current story
            let still_on = this
                .update(cx, |app, _| app.online.discover.play_generation == play_gen)
                .unwrap_or(false);
            if still_on && res.is_ok() && let Some(nv) = next_vid {
                cx.background_executor()
                    .spawn(async move {
                        let _ = catalog::prepare_episode_stream(&nv, quality);
                    })
                    .detach();
            }

            Self::apply_discover_stream(this, play_gen, None, res, cx);
        })
        .detach();
    }

    pub fn reload_drama_favorites(&mut self, cx: &mut Context<Self>) {
        if let Ok(favs) = self.db.list_drama_favorites() {
            let urls: Vec<String> = favs
                .iter()
                .filter(|f| !f.cover.is_empty() && !self.online.covers.contains_key(&f.cover))
                .map(|f| f.cover.clone())
                .collect();
            self.online.favorites = favs;
            if !urls.is_empty() {
                cx.spawn(async move |this, cx| Self::fetch_covers_bg(this, urls, cx).await)
                    .detach();
            }
        }
    }

    pub fn toggle_current_series_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(sid) = self.online.detail.series_id.clone() else {
            return;
        };
        let (title, cover, ep_cnt) = if let Some(d) = &self.online.detail.detail {
            let t = if !d.meta.title.is_empty() {
                d.meta.title.clone()
            } else {
                d.episodes.title.clone()
            };
            let c = if !d.meta.cover.is_empty() {
                d.meta.cover.clone()
            } else {
                d.episodes.cover.clone()
            };
            (t, c, d.episodes.episodes.len() as u32)
        } else {
            (
                self.online.detail.prefill_title.clone(),
                self.online.detail.prefill_cover.clone(),
                0,
            )
        };
        if let Ok(now_fav) = self.db.toggle_drama_favorite(&sid, &title, &cover, ep_cnt) {
            self.reload_drama_favorites(cx);
            cx.background_executor()
                .spawn(async move { catalog::try_collect_series_remote(sid, now_fav) })
                .detach();
            cx.notify();
        }
    }

    pub fn toggle_current_episode_like(&mut self, cx: &mut Context<Self>) {
        let (Some(vid), Some(sid)) = (
            self.online.detail.active_vid.clone(),
            self.online.detail.series_id.clone(),
        ) else {
            return;
        };
        if let Ok(now_liked) = self.db.toggle_episode_like(&vid, &sid) {
            cx.background_executor()
                .spawn(async move { catalog::try_digg_video_remote(vid, sid, now_liked) })
                .detach();
            cx.notify();
        }
    }

    pub fn load_series_reviews(&mut self, reset: bool, cx: &mut Context<Self>) {
        let Some(sid) = self.online.detail.series_id.clone() else {
            return;
        };
        if reset {
            self.online.detail.reviews.clear();
            self.online.detail.reviews_cursor.clear();
            self.online.detail.reviews_has_more = false;
        }
        self.online.detail.reviews_loading = true;
        let cursor = self.online.detail.reviews_cursor.clone();
        let gen_id = self.online.detail.generation;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::fetch_series_reviews(&sid, &cursor) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.online.detail.generation != gen_id {
                    return;
                }
                app.online.detail.reviews_loading = false;
                if let Ok(rp) = res {
                    if !rp.score.is_empty() {
                        app.online.detail.reviews_score = rp.score;
                    }
                    if rp.score_cnt > 0 {
                        app.online.detail.reviews_score_cnt = rp.score_cnt;
                    }
                    if !rp.tag_stats.is_empty() {
                        app.online.detail.reviews_tags = rp.tag_stats;
                    }
                    if rp.page.total > 0 {
                        app.online.detail.reviews_total = rp.page.total;
                    }
                    if reset {
                        app.online.detail.reviews = rp.page.items;
                    } else {
                        app.online.detail.reviews.extend(rp.page.items);
                    }
                    app.online.detail.reviews_cursor = rp.page.next_cursor;
                    app.online.detail.reviews_has_more = rp.page.has_more;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load_episode_comments(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (Some(vid), Some(sid)) = (
            self.online.detail.active_vid.clone(),
            self.online.detail.series_id.clone(),
        ) else {
            return;
        };
        if reset {
            self.online.detail.ep_comments.clear();
            self.online.detail.ep_comments_cursor.clear();
            self.online.detail.ep_comments_has_more = false;
            self.online.detail.ep_comments_total = 0;
        }
        self.online.detail.ep_comments_loading = true;
        let cursor = self.online.detail.ep_comments_cursor.clone();
        let play_gen = self.online.detail.play_generation;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::fetch_episode_comments(&vid, &sid, &cursor) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.online.detail.play_generation != play_gen {
                    return;
                }
                app.online.detail.ep_comments_loading = false;
                if let Ok(cp) = res {
                    if cp.total > 0 {
                        app.online.detail.ep_comments_total = cp.total;
                    }
                    if reset {
                        app.online.detail.ep_comments = cp.items;
                    } else {
                        app.online.detail.ep_comments.extend(cp.items);
                    }
                    app.online.detail.ep_comments_cursor = cp.next_cursor;
                    app.online.detail.ep_comments_has_more = cp.has_more;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn tick_danmaku(&mut self) {
        let in_discover =
            self.tab == ONLINE_DISCOVER && self.online.detail.series_id.is_none();
        if (!self.online.detail.theater && !in_discover)
            || !self.online.detail.danmaku_enabled
            || (in_discover && self.online.discover.clean_screen)
        {
            return;
        }
        let Some(emb) = &mut self.embedded else {
            return;
        };
        emb.prune_danmaku();
        let Some(now_ms) = emb.current_time_ms() else {
            return;
        };
        // If the user seeked backwards, reposition danmaku cursor
        if now_ms + 1500 < self.online.detail.danmaku_last_ms {
            self.online.detail.danmaku_cursor = self
                .online
                .detail
                .danmaku_items
                .partition_point(|d| d.offset_ms < now_ms);
        }
        self.online.detail.danmaku_last_ms = now_ms;

        let mut emitted = 0usize;
        while self.online.detail.danmaku_cursor < self.online.detail.danmaku_items.len() {
            let d = &self.online.detail.danmaku_items[self.online.detail.danmaku_cursor];
            if d.offset_ms > now_ms {
                break;
            }
            // Skip stale danmaku if user jumped far forward (>2s ago)
            if now_ms.saturating_sub(d.offset_ms) <= 2000 && emitted < 3 {
                let lane = self.online.detail.danmaku_lane;
                self.online.detail.danmaku_lane = lane.wrapping_add(1);
                emb.emit_danmaku(&d.text, lane);
                emitted += 1;
            }
            self.online.detail.danmaku_cursor += 1;
        }
    }

    pub fn load_browse(&mut self, reset: bool, cx: &mut Context<Self>) {
        if reset {
            self.online.browse.offset = 0;
            self.online.browse.next_offset = 0;
            self.online.browse.session_id.clear();
            self.online.browse.items.clear();
        }
        self.online.browse.generation += 1;
        let generation = self.online.browse.generation;
        self.online.browse.loading = true;
        self.online.browse.error = None;
        let need_panel = !self.online.browse.panel_loaded;
        let filters = self.online.browse.filters.clone();
        let offset = self.online.browse.next_offset;
        let session_id = self.online.browse.session_id.clone();
        cx.notify();

        let use_warmup =
            reset && need_panel && filters == BrowseFilters::default() && offset == 0;
        cx.spawn(async move |this, cx| {
            let (panel_res, page_res) = cx
                .background_executor()
                .spawn(async move {
                    if use_warmup && let Some(bundle) = catalog::take_cold_warmup_browse() {
                        return bundle;
                    }
                    catalog::fetch_browse_bundle(need_panel, &filters, offset, &session_id)
                })
                .await;

            let urls: Vec<String> = this
                .update(cx, |app, cx| {
                    if app.online.browse.generation != generation {
                        return vec![];
                    }
                    app.online.browse.loading = false;
                    if let Some(Ok(rows)) = panel_res {
                        app.online.browse.panel = rows;
                        app.online.browse.panel_loaded = true;
                    }
                    let mut to_fetch = vec![];
                    match page_res {
                        Ok(page) => {
                            for it in &page.items {
                                if !it.cover.is_empty() && !app.online.covers.contains_key(&it.cover)
                                {
                                    to_fetch.push(it.cover.clone());
                                }
                            }
                            if reset {
                                app.online.browse.items = page.items;
                            } else {
                                app.online.browse.items.extend(page.items);
                            }
                            app.online.browse.offset = offset;
                            app.online.browse.next_offset = page.next_offset;
                            app.online.browse.has_more = page.has_more;
                            if !page.session_id.is_empty() {
                                app.online.browse.session_id = page.session_id;
                            }
                        }
                        Err(e) => app.online.browse.error = Some(e),
                    }
                    cx.notify();
                    to_fetch
                })
                .unwrap_or_default();

            Self::fetch_covers_bg(this, urls, cx).await;
        })
        .detach();
    }

    pub fn load_rank(&mut self, reset: bool, cx: &mut Context<Self>) {
        if reset {
            self.online.rank.offset = 0;
            self.online.rank.next_offset = 0;
            self.online.rank.session_id.clear();
            self.online.rank.items.clear();
        }
        self.online.rank.generation += 1;
        let generation = self.online.rank.generation;
        self.online.rank.loading = true;
        self.online.rank.error = None;

        let (selected, sub) = self
            .online
            .rank
            .tabs
            .get(self.online.rank.tab_idx)
            .map(|t| {
                let s = t
                    .subs
                    .get(self.online.rank.sub_idx)
                    .map(|x| x.id.clone())
                    .unwrap_or_default();
                (t.id.clone(), s)
            })
            .unwrap_or_default();
        let offset = self.online.rank.next_offset;
        let session_id = self.online.rank.session_id.clone();
        let rank_version = self.online.rank.rank_version.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    catalog::fetch_rank(&selected, &sub, offset, &session_id, &rank_version)
                })
                .await;

            let urls: Vec<String> = this
                .update(cx, |app, cx| {
                    if app.online.rank.generation != generation {
                        return vec![];
                    }
                    app.online.rank.loading = false;
                    let mut to_fetch = vec![];
                    match res {
                        Ok(page) => {
                            if !page.tabs.is_empty() {
                                app.online.rank.tabs = page.tabs;
                            }
                            for it in &page.items {
                                if !it.cover.is_empty() && !app.online.covers.contains_key(&it.cover)
                                {
                                    to_fetch.push(it.cover.clone());
                                }
                            }
                            if reset {
                                app.online.rank.items = page.items;
                            } else {
                                app.online.rank.items.extend(page.items);
                            }
                            app.online.rank.offset = offset;
                            app.online.rank.next_offset = page.next_offset;
                            app.online.rank.has_more = page.has_more;
                            if !page.session_id.is_empty() {
                                app.online.rank.session_id = page.session_id;
                            }
                            if !page.rank_version.is_empty() {
                                app.online.rank.rank_version = page.rank_version;
                            }
                        }
                        Err(e) => app.online.rank.error = Some(e),
                    }
                    cx.notify();
                    to_fetch
                })
                .unwrap_or_default();

            Self::fetch_covers_bg(this, urls, cx).await;
        })
        .detach();
    }

    pub fn run_search(&mut self, keyword: String, reset: bool, cx: &mut Context<Self>) {
        let kw = keyword.trim().to_string();
        if kw.is_empty() {
            return;
        }
        self.tab = ONLINE_SEARCH;
        self.online.detail.series_id = None;
        if reset {
            self.online.search.keyword = kw.clone();
            self.online.search.offset = 0;
            self.online.search.next_offset = 0;
            self.online.search.search_id.clear();
            self.online.search.items.clear();
        }
        self.online.search.generation += 1;
        let generation = self.online.search.generation;
        self.online.search.loading = true;
        self.online.search.error = None;
        let offset = self.online.search.next_offset;
        let search_id = self.online.search.search_id.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::search_series(&kw, offset, &search_id) })
                .await;

            let urls: Vec<String> = this
                .update(cx, |app, cx| {
                    if app.online.search.generation != generation {
                        return vec![];
                    }
                    app.online.search.loading = false;
                    let mut to_fetch = vec![];
                    match res {
                        Ok(page) => {
                            for it in &page.items {
                                if !it.cover.is_empty() && !app.online.covers.contains_key(&it.cover)
                                {
                                    to_fetch.push(it.cover.clone());
                                }
                            }
                            if reset {
                                app.online.search.items = page.items;
                            } else {
                                app.online.search.items.extend(page.items);
                            }
                            app.online.search.offset = offset;
                            app.online.search.next_offset = page.next_offset;
                            app.online.search.has_more = page.has_more;
                            if !page.search_id.is_empty() {
                                app.online.search.search_id = page.search_id;
                            }
                        }
                        Err(e) => app.online.search.error = Some(e),
                    }
                    cx.notify();
                    to_fetch
                })
                .unwrap_or_default();

            Self::fetch_covers_bg(this, urls, cx).await;
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_series_and_play(
        &mut self,
        series_id: String,
        prefill_title: String,
        prefill_cover: String,
        ep_index: u32,
        last_vid: String,
        window_handle: Option<AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        self.open_series(series_id.clone(), prefill_title.clone(), prefill_cover, cx);
        self.online.detail.theater = true;
        self.online.detail.controls_visible = true;
        self.online.detail.active_ep = Some(ep_index);
        self.online.detail.playing_status = Some(format!("正在恢复第 {ep_index} 集…"));

        // If playback metadata (content_type / video_platform) for `last_vid` is already registered
        // in memory (same session), start playing immediately; otherwise wait for `fetch_detail`
        // to register exact EpisodePlaybackMetadata (critical for comic series ct=1004!).
        let has_meta = !last_vid.is_empty()
            && hongguo_api::play_url::feed_content_type(&last_vid).is_some();
        if has_meta {
            self.play_online_episode(prefill_title, ep_index, last_vid, window_handle, cx);
        } else {
            let gen_id = self.online.detail.generation;
            cx.spawn(async move |this, cx| {
                let res = cx
                    .background_executor()
                    .spawn(async move { catalog::fetch_detail(&series_id) })
                    .await;
                if let Ok(d) = res {
                    let target = d
                        .episodes
                        .episodes
                        .iter()
                        .find(|e| e.vid_index == ep_index)
                        .or_else(|| {
                            (!last_vid.is_empty())
                                .then(|| d.episodes.episodes.iter().find(|e| e.vid == last_vid))
                                .flatten()
                        })
                        .or_else(|| d.episodes.episodes.first())
                        .map(|e| (e.vid_index, e.vid.clone()));
                    if let Some((idx, vid)) = target {
                        let _ = this.update(cx, |app, cx| {
                            if app.online.detail.generation == gen_id {
                                app.play_online_episode(
                                    prefill_title,
                                    idx,
                                    vid,
                                    window_handle,
                                    cx,
                                );
                            }
                        });
                    }
                }
            })
            .detach();
        }
    }

    pub fn open_series(
        &mut self,
        series_id: String,
        prefill_title: String,
        prefill_cover: String,
        cx: &mut Context<Self>,
    ) {
        self.embedded = None;
        self.search.setHidden(true);
        self.online.detail.series_id = Some(series_id.clone());
        self.online.detail.prefill_title = prefill_title;
        self.online.detail.prefill_cover = prefill_cover;
        self.online.detail.detail = None;
        self.online.detail.loading = true;
        self.online.detail.error = None;
        self.online.detail.active_ep = None;
        self.online.detail.active_vid = None;
        self.online.detail.playing_status = None;
        self.online.detail.detail_tab = 0;
        let resume_chunk = self
            .online
            .history
            .iter()
            .find(|h| h.series_id == series_id)
            .map(|h| (h.last_ep.saturating_sub(1) / 50) as usize)
            .unwrap_or(0);
        self.online.detail.ep_chunk = resume_chunk;
        self.online.detail.reviews.clear();
        self.online.detail.reviews_score.clear();
        self.online.detail.reviews_score_cnt = 0;
        self.online.detail.reviews_tags.clear();
        self.online.detail.reviews_total = 0;
        self.online.detail.generation += 1;
        let generation = self.online.detail.generation;
        self.load_series_reviews(true, cx);
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { catalog::fetch_detail(&series_id) })
                .await;

            let (cover_url, prefetch_vids) = this
                .update(cx, |app, cx| {
                    if app.online.detail.generation != generation {
                        return (None, vec![]);
                    }
                    app.online.detail.loading = false;
                    match res {
                        Ok(d) => {
                            let cov = if !d.meta.cover.is_empty() {
                                d.meta.cover.clone()
                            } else {
                                d.episodes.cover.clone()
                            };
                            let need = !cov.is_empty() && !app.online.covers.contains_key(&cov);
                            let vids: Vec<String> = d
                                .episodes
                                .episodes
                                .iter()
                                .take(10)
                                .map(|e| e.vid.clone())
                                .collect();
                            app.online.detail.detail = Some(d);
                            cx.notify();
                            (need.then_some(cov), vids)
                        }
                        Err(e) => {
                            app.online.detail.error = Some(e);
                            cx.notify();
                            (None, vec![])
                        }
                    }
                })
                .unwrap_or_default();

            // Silently prefetch first 5 episode play models (lightweight JSON only, no bandwidth contention)
            if !prefetch_vids.is_empty() {
                cx.background_executor()
                    .spawn(async move {
                        catalog::prefetch_series_models(prefetch_vids);
                    })
                    .detach();
            }

            if let Some(u) = cover_url {
                Self::fetch_covers_bg(this, vec![u], cx).await;
            }
        })
        .detach();
    }

    pub fn close_series(&mut self) {
        self.embedded = None;
        self.online.detail.theater = false;
        self.online.detail.series_id = None;
        self.search.setHidden(self.tab == ONLINE_DISCOVER);
    }

    pub fn exit_theater(&mut self) {
        self.embedded = None;
        self.online.detail.theater = false;
        self.online.detail.play_generation += 1;
    }

    pub fn step_online_episode(&mut self, delta: i8, cx: &mut Context<Self>) {
        if !self.online.detail.theater || delta == 0 {
            return;
        }
        let Some(cur) = self.online.detail.active_ep else {
            return;
        };
        let target_idx = if delta > 0 {
            cur.saturating_add(delta as u32)
        } else {
            cur.saturating_sub(delta.unsigned_abs() as u32)
        };
        let max_ep = self
            .online
            .detail
            .detail
            .as_ref()
            .and_then(|d| d.episodes.episodes.last().map(|e| e.vid_index))
            .unwrap_or(cur);
        let target_idx = target_idx.clamp(1, max_ep);
        if target_idx == cur {
            return;
        }
        let target = self.online.detail.detail.as_ref().and_then(|d| {
            let title = if !d.meta.title.is_empty() {
                d.meta.title.clone()
            } else {
                d.episodes.title.clone()
            };
            d.episodes
                .episodes
                .iter()
                .find(|e| e.vid_index == target_idx)
                .map(|e| (title, e.vid_index, e.vid.clone()))
        });
        if let Some((title, idx, vid)) = target {
            self.play_online_episode_inner(title, idx, vid, None, true, cx);
        }
    }

    pub fn play_next_online_episode(&mut self, cx: &mut Context<Self>) {
        if !self.online.detail.auto_next {
            return;
        }
        self.step_online_episode(1, cx);
    }

    pub fn play_online_episode(
        &mut self,
        title: String,
        ep_index: u32,
        vid: String,
        window_handle: Option<AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        self.play_online_episode_inner(title, ep_index, vid, window_handle, false, cx);
    }

    fn play_online_episode_inner(
        &mut self,
        title: String,
        ep_index: u32,
        vid: String,
        window_handle: Option<AnyWindowHandle>,
        debounce: bool,
        cx: &mut Context<Self>,
    ) {
        let upcoming_vids: Vec<String> = self
            .online
            .detail
            .detail
            .as_ref()
            .map(|d| {
                d.episodes
                    .episodes
                    .iter()
                    .filter(|e| e.vid_index > ep_index && e.vid_index <= ep_index + 5)
                    .map(|e| e.vid.clone())
                    .collect()
            })
            .unwrap_or_default();
        let prev_ep = self.online.detail.active_ep;
        let direction: i8 = match prev_ep {
            Some(p) if ep_index > p => 1,
            Some(p) if ep_index < p => -1,
            _ => 0,
        };
        // Immediate 0ms visual slide + pause + clear old danmaku
        if let Some(emb) = &mut self.embedded {
            emb.pause();
            emb.clear_danmaku();
            if direction != 0 {
                emb.trigger_slide(direction);
            }
        }
        let quality = self.online.detail.quality;
        self.online.detail.active_ep = Some(ep_index);
        self.online.detail.active_vid = Some(vid.clone());
        if let Some(sid) = self.online.detail.series_id.clone() {
            let (cov, ep_cnt) = if let Some(d) = &self.online.detail.detail {
                let c = if !d.meta.cover.is_empty() {
                    d.meta.cover.clone()
                } else {
                    d.episodes.cover.clone()
                };
                (c, d.episodes.episodes.len() as u32)
            } else {
                (self.online.detail.prefill_cover.clone(), 0)
            };
            let _ = self
                .db
                .record_drama_history(&sid, &title, &cov, ep_cnt, ep_index, &vid);
            self.reload_drama_history(cx);
        }
        self.online.detail.theater = true;
        self.search.setHidden(true);
        self.online.detail.play_generation += 1;
        let play_gen = self.online.detail.play_generation;
        self.online.detail.playing_status = Some(format!("正在加载第 {ep_index} 集…"));
        self.online.detail.danmaku_items.clear();
        self.online.detail.danmaku_cursor = 0;
        self.online.detail.danmaku_last_ms = 0;
        self.load_episode_comments(true, cx);
        cx.notify();

        let sid_for_dm = self.online.detail.series_id.clone().unwrap_or_default();
        let vid_for_dm = vid.clone();
        cx.spawn(async move |this, cx| {
            let dm_res = cx
                .background_executor()
                .spawn(async move { catalog::fetch_danmaku(&vid_for_dm, &sid_for_dm, 180_000) })
                .await;
            if let Ok(items) = dm_res {
                let _ = this.update(cx, |app, _| {
                    if app.online.detail.play_generation == play_gen {
                        app.online.detail.danmaku_items = items;
                        app.online.detail.danmaku_cursor = 0;
                    }
                });
            }
        })
        .detach();

        let _ = title;
        cx.spawn(async move |this, cx| {
            // Brief 160ms coalesce on wheel scrolls so rapid flicking skips intermediate episodes with 0 network waste
            if debounce {
                Timer::after(std::time::Duration::from_millis(160)).await;
                let still_current = this
                    .update(cx, |app, _| app.online.detail.play_generation == play_gen)
                    .unwrap_or(false);
                if !still_current {
                    return;
                }
            }

            let res = cx
                .background_executor()
                .spawn(async move { catalog::prepare_episode_stream(&vid, quality) })
                .await;

            // Only pre-warm next episode if the user stayed on this episode (don't waste bandwidth during rapid scrolling)
            let still_current = this
                .update(cx, |app, _| app.online.detail.play_generation == play_gen)
                .unwrap_or(false);
            if !still_current {
                return;
            }

            if res.is_ok() && !upcoming_vids.is_empty() {
                cx.background_executor()
                    .spawn(async move {
                        let next_vid = upcoming_vids[0].clone();
                        catalog::prefetch_series_models(upcoming_vids);
                        let _ = catalog::prepare_episode_stream(&next_vid, quality);
                    })
                    .detach();
            }

            let target_window = window_handle;
            let _ = this.update(cx, |app, cx| {
                if app.online.detail.play_generation != play_gen || !app.online.detail.theater {
                    return;
                }
                let wh = target_window.unwrap_or(app.main_window);
                match res {
                    Ok(stream) => {
                        app.checkpoint();
                        app.player = None;
                        let attached = if let Some(emb) = &mut app.embedded {
                            emb.load_url(&stream.url)
                        } else {
                            let right_w = if app.online.detail.theater_panel_open {
                                340.0
                            } else {
                                0.0
                            };
                            match wh.update(cx, |_, window, _| {
                                EmbeddedPlayer::attach_url(
                                    window,
                                    0.0,
                                    52.0,
                                    right_w,
                                    52.0,
                                    &stream.url,
                                )
                            }) {
                                Ok(Ok(mut emb)) => {
                                    emb.set_gravity(app.online.detail.gravity_mode);
                                    emb.set_rate(app.online.detail.playback_rate);
                                    emb.set_muted(app.online.detail.muted);
                                    app.embedded = Some(emb);
                                    app.online.detail.is_playing = true;
                                    Ok(())
                                }
                                Ok(Err(e)) => Err(e),
                                Err(_) => Err("无法绑定主窗口"),
                            }
                        };
                        match attached {
                            Ok(()) => {
                                app.online.detail.playing_status = Some(format!(
                                    "第 {ep_index} 集 · {}p · 流式硬解 ({})",
                                    stream.definition,
                                    if stream.codec.is_empty() {
                                        "原生硬解"
                                    } else {
                                        &stream.codec
                                    }
                                ));
                            }
                            Err(e) => {
                                app.online.detail.playing_status = Some(format!("播放器加载失败：{e}"));
                            }
                        }
                    }
                    Err(e) => {
                        app.online.detail.playing_status = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    async fn fetch_covers_bg(this: WeakEntity<Self>, urls: Vec<String>, cx: &mut AsyncApp) {
        // Launch all cover fetches concurrently and stream each image into UI as soon as it arrives
        for url in urls {
            let this_c = this.clone();
            cx.spawn(async move |cx| {
                let u = url.clone();
                let img_opt = cx
                    .background_executor()
                    .spawn(async move { catalog::fetch_cover(&u) })
                    .await;
                if let Some(img) = img_opt {
                    let _ = this_c.update(cx, |app, cx| {
                        app.online.covers.insert(url, img);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    pub fn online_nav(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let collapsed = self.sidebar_collapsed;
        let fav_cnt = self.online.favorites.len();
        let hist_cnt = self.online.history.len();
        let items = [
            (ONLINE_DISCOVER, "▶", "发现", None),
            (ONLINE_BROWSE, "▦", "分类剧库", None),
            (ONLINE_SEARCH, "⌕", "搜索", None),
            (ONLINE_RANK, "★", "热播排行榜", None),
            (ONLINE_FAVORITES, "♥", "我的收藏", Some(fav_cnt)),
            (ONLINE_HISTORY, "◷", "最近观看", Some(hist_cnt)),
        ];
        div()
            .mt_3()
            .when(!collapsed, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.muted))
                        .px_3()
                        .mb_2()
                        .child("探索好故事"),
                )
            })
            .children(items.into_iter().map(|(tab_id, icon, name, count)| {
                let selected = self.tab == tab_id && self.online.detail.series_id.is_none();
                div()
                    .id(("online-nav", tab_id))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .when(collapsed, |d| d.justify_center())
                    .h(px(38.))
                    .mb_1()
                    .rounded_lg()
                    .px(px(if collapsed { 0. } else { 12. }))
                    .gap_3()
                    .when(selected, |d| {
                        d.bg(rgb(t.active_nav_bg))
                            .text_color(rgb(t.active_nav_text))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!selected, |d| {
                        d.text_color(rgb(t.sub))
                            .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                    })
                    .child(
                        div()
                            .w_4()
                            .text_base()
                            .text_center()
                            .when(selected, |d| d.text_color(rgb(t.accent_text)))
                            .child(icon),
                    )
                    .when(!collapsed, |d| {
                        d.child(div().flex_1().child(name))
                            .when_some(count, |d, n| {
                                d.child(div().text_xs().text_color(rgb(t.muted)).child(n.to_string()))
                            })
                            .when(count.is_none() && selected, |d| {
                                d.child(div().size(px(6.)).rounded_full().bg(rgb(t.accent)))
                            })
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.close_series();
                        app.switch(tab_id);
                        if tab_id == ONLINE_DISCOVER {
                            if app.online.discover.items.is_empty() {
                                app.load_discover(true, cx);
                            } else {
                                app.play_discover_current(0, false, cx);
                            }
                        } else if tab_id == ONLINE_BROWSE && app.online.browse.items.is_empty() {
                            app.load_browse(true, cx);
                        } else if tab_id == ONLINE_RANK && app.online.rank.items.is_empty() {
                            app.load_rank(true, cx);
                        } else if tab_id == ONLINE_FAVORITES {
                            app.reload_drama_favorites(cx);
                        } else if tab_id == ONLINE_HISTORY {
                            app.reload_drama_history(cx);
                        }
                        cx.notify();
                    }))
            }))
    }

    pub fn online_view(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        if self.online.detail.series_id.is_some() {
            return self.detail_view(cx).into_any_element();
        }
        match self.tab {
            ONLINE_DISCOVER => self.discover_view(cx).into_any_element(),
            ONLINE_RANK => self.rank_view(cx).into_any_element(),
            ONLINE_SEARCH => self.search_view(window, cx).into_any_element(),
            ONLINE_FAVORITES => self.favorites_view(window, cx).into_any_element(),
            ONLINE_HISTORY => self.history_view(window, cx).into_any_element(),
            _ => self.browse_view(window, cx).into_any_element(),
        }
    }

    fn discover_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let st = &self.online.discover;
        let current = st.items.get(st.current_idx).cloned();
        let danmaku_on = self.online.detail.danmaku_enabled;
        let is_fav = current
            .as_ref()
            .is_some_and(|it| self.db.is_drama_favorite(&it.series_id));
        let cur_for_fav = current.clone();
        let drawer_mode = st.drawer;
        let drawer_detail = st.drawer_detail.clone();
        let drawer_loading = st.drawer_loading;
        let active_ep = st.active_ep.unwrap_or(1);

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(t.bg))
            // Top bar (56px): title + channel tabs + refresh
            .child(
                div()
                    .h(px(56.))
                    .flex_shrink_0()
                    .px_6()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(t.ink))
                            .child("发现"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded_lg()
                            .bg(rgb(t.card_bg))
                            .border_1()
                            .border_color(rgb(t.border))
                            .children(DISCOVER_CHANNELS.iter().enumerate().map(|(i, (_, label))| {
                                let active = st.channel_idx == i;
                                div()
                                    .id(("dch", i))
                                    .cursor_pointer()
                                    .px_4()
                                    .py_1()
                                    .rounded_md()
                                    .text_xs()
                                    .when(active, |d| {
                                        if self.dark_mode {
                                            d.bg(rgb(t.active_nav_bg))
                                                .text_color(rgb(t.active_nav_text))
                                                .font_weight(FontWeight::SEMIBOLD)
                                        } else {
                                            d.bg(rgb(t.accent))
                                                .text_color(white())
                                                .font_weight(FontWeight::SEMIBOLD)
                                        }
                                    })
                                    .when(!active, |d| {
                                        d.text_color(rgb(t.sub)).hover(|s| s.text_color(rgb(t.ink)))
                                    })
                                    .child(*label)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if app.online.discover.channel_idx != i {
                                            app.online.discover.channel_idx = i;
                                            app.load_discover(true, cx);
                                        }
                                    }))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.muted))
                                    .child("滚轮 / ↑↓ 切换故事"),
                            )
                            .child(
                                div()
                                    .id("disc-refresh")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(t.card_bg))
                                    .border_1()
                                    .border_color(rgb(t.border))
                                    .hover(|s| s.bg(rgb(t.card_hover)))
                                    .text_xs()
                                    .text_color(rgb(t.sub))
                                    .child("换一批")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.load_discover(true, cx);
                                    })),
                            ),
                    ),
            )
            // Middle stage: video area + right 84px action rail
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        // Embedded AVPlayerView occupies this area; show poster backdrop while loading
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .bg(rgb(t.stage_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(
                                current
                                    .as_ref()
                                    .and_then(|it| self.online.covers.get(&it.cover).cloned()),
                                |d, pic| {
                                    d.child(
                                        img(pic)
                                            .h_full()
                                            .max_w(px(460.))
                                            .object_fit(ObjectFit::Contain),
                                    )
                                },
                            )
                            .when(self.embedded.is_none(), |d| {
                                let has_err = st.error.is_some()
                                    || st
                                        .status
                                        .as_deref()
                                        .is_some_and(|s| s.contains("失败") || s.contains("无法") || s.contains("超时"));
                                d.child(
                                    div()
                                        .absolute()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_3()
                                        .px_5()
                                        .py_3()
                                        .rounded_xl()
                                        .bg(rgba(0x0d0d11dd))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(white())
                                                .child(if let Some(err) = &st.error {
                                                    err.clone()
                                                } else if let Some(msg) = &st.status {
                                                    msg.clone()
                                                } else {
                                                    "正在加载发现流…".into()
                                                }),
                                        )
                                        .when(has_err, |d| {
                                            d.child(
                                                div()
                                                    .id("disc-retry")
                                                    .cursor_pointer()
                                                    .px_4()
                                                    .py_1()
                                                    .rounded_full()
                                                    .bg(rgb(ACCENT))
                                                    .hover(|s| s.bg(rgb(0xc93629)))
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(white())
                                                    .child("点击重试")
                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                        if app.online.discover.items.is_empty() {
                                                            app.load_discover(true, cx);
                                                        } else {
                                                            app.play_discover_current(0, false, cx);
                                                        }
                                                    })),
                                            )
                                        }),
                                )
                            }),
                    )
                    // Inline 320px side drawer for Episodes / Detail (no page navigation!)
                    .when_some(drawer_mode, |d, mode| {
                        d.child(
                            div()
                                .w(px(320.))
                                .flex_shrink_0()
                                .h_full()
                                .bg(rgb(t.card_bg))
                                .border_l_1()
                                .border_color(rgb(t.border))
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .pb_2()
                                        .border_b_1()
                                        .border_color(rgb(t.border))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_4()
                                                .child(
                                                    div()
                                                        .id("ddrawer-tab-eps")
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .when(mode == 0, |d| {
                                                            d.font_weight(FontWeight::BOLD)
                                                                .text_color(rgb(t.ink))
                                                        })
                                                        .when(mode != 0, |d| {
                                                            d.text_color(rgb(t.sub))
                                                                .hover(|s| s.text_color(rgb(t.ink)))
                                                        })
                                                        .child("选集")
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.online.discover.drawer = Some(0);
                                                            cx.notify();
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .id("ddrawer-tab-info")
                                                        .cursor_pointer()
                                                        .text_xs()
                                                        .when(mode == 1, |d| {
                                                            d.font_weight(FontWeight::BOLD)
                                                                .text_color(rgb(t.ink))
                                                        })
                                                        .when(mode != 1, |d| {
                                                            d.text_color(rgb(t.sub))
                                                                .hover(|s| s.text_color(rgb(t.ink)))
                                                        })
                                                        .child("详情")
                                                        .on_click(cx.listener(|app, _, _, cx| {
                                                            app.online.discover.drawer = Some(1);
                                                            cx.notify();
                                                        })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("ddrawer-close")
                                                .cursor_pointer()
                                                .px_2()
                                                .py(px(2.))
                                                .rounded_md()
                                                .hover(|s| s.bg(rgb(t.elevated)))
                                                .text_xs()
                                                .text_color(rgb(t.sub))
                                                .child("×")
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    app.online.discover.drawer = None;
                                                    cx.notify();
                                                })),
                                        ),
                                )
                                .when(drawer_loading, |d| {
                                    d.child(
                                        div()
                                            .py_8()
                                            .text_center()
                                            .text_xs()
                                            .text_color(rgb(t.sub))
                                            .child("正在加载剧集列表…"),
                                    )
                                })
                                .when_some(drawer_detail, |d, det| {
                                    d.when(mode == 0, |d| {
                                        d.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!(
                                                    "共 {} 集 · 点击直接原地播放",
                                                    det.episodes.episodes.len()
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(("ddrawer-eps-scroll", st.current_idx))
                                                .flex_1()
                                                .min_h_0()
                                                .overflow_y_scroll()
                                                .child(
                                                    div().flex().flex_col().gap_2().children(
                                                        det.episodes.episodes.chunks(5).map(|row| {
                                                            div()
                                                                .flex()
                                                                .gap_2()
                                                                .children(row.iter().map(|ep| {
                                                                    let idx = ep.vid_index;
                                                                    let vid = ep.vid.clone();
                                                                    let active = active_ep == idx;
                                                                    div()
                                                                        .id(("ddep", idx as usize))
                                                                        .flex_1()
                                                                        .h(px(34.))
                                                                        .rounded_md()
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .text_xs()
                                                                        .cursor_pointer()
                                                                        .when(active, |d| {
                                                                            d.bg(rgb(ACCENT))
                                                                                .text_color(white())
                                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                        })
                                                                        .when(!active, |d| {
                                                                            d.bg(rgb(t.elevated))
                                                                                .text_color(rgb(t.ink))
                                                                                .hover(|s| s.bg(rgb(t.card_hover)))
                                                                        })
                                                                        .child(format!("{idx}"))
                                                                        .on_click(cx.listener(
                                                                            move |app, _, _, cx| {
                                                                                app.play_discover_episode(
                                                                                    idx,
                                                                                    vid.clone(),
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        ))
                                                                }))
                                                                .children((row.len()..5).map(|_| div().flex_1()))
                                                        }),
                                                    ),
                                                ),
                                        )
                                    })
                                    .when(mode == 1, |d| {
                                        let title = if !det.meta.title.is_empty() {
                                            det.meta.title.clone()
                                        } else {
                                            det.episodes.title.clone()
                                        };
                                        d.child(
                                            div()
                                                .id(("ddrawer-info-scroll", st.current_idx))
                                                .flex_1()
                                                .min_h_0()
                                                .overflow_y_scroll()
                                                .flex()
                                                .flex_col()
                                                .gap_3()
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(rgb(t.ink))
                                                        .child(title),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.sub))
                                                        .child(format!(
                                                            "共 {} 集 · {} · {}",
                                                            det.episodes.episodes.len(),
                                                            if det.meta.series_status == 1 {
                                                                "已完结"
                                                            } else {
                                                                "连载中"
                                                            },
                                                            det.meta.tags.join(" / ")
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.text_body))
                                                        .child(det.meta.intro.clone()),
                                                ),
                                        )
                                    })
                                }),
                        )
                    })
                    .child(
                        // Right 84px floating action column
                        div()
                            .w(px(84.))
                            .flex_shrink_0()
                            .h_full()
                            .bg(rgb(t.sidebar_bg))
                            .border_l_1()
                            .border_color(rgb(t.border))
                            .py_5()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_5()
                                    .child(
                                        div()
                                            .id("disc-fav")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .size(px(40.))
                                                    .rounded_full()
                                                    .bg(rgb(if is_fav { t.accent_soft } else { t.elevated }))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_base()
                                                    .text_color(rgb(if is_fav { t.accent_text } else { t.ink }))
                                                    .child(if is_fav { "♥" } else { "♡" }),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(if is_fav { t.accent_text } else { t.sub }))
                                                    .child(if is_fav { "已收藏" } else { "收藏" }),
                                            )
                                            .on_click(cx.listener(move |app, _, _, cx| {
                                                if let Some(it) = &cur_for_fav {
                                                    app.toggle_drama_favorite_item(
                                                        it.series_id.clone(),
                                                        it.title.clone(),
                                                        it.cover.clone(),
                                                        it.episode_cnt,
                                                        cx,
                                                    );
                                                }
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("disc-eps")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .size(px(40.))
                                                    .rounded_full()
                                                    .bg(rgb(if drawer_mode == Some(0) {
                                                        t.accent_soft
                                                    } else {
                                                        t.elevated
                                                    }))
                                                    .hover(|s| s.bg(rgb(t.card_hover)))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_base()
                                                    .text_color(rgb(if drawer_mode == Some(0) {
                                                        t.accent_text
                                                    } else {
                                                        t.ink
                                                    }))
                                                    .child("≡"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(if drawer_mode == Some(0) {
                                                        t.accent_text
                                                    } else {
                                                        t.sub
                                                    }))
                                                    .child("选集"),
                                            )
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.toggle_discover_drawer(0, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("disc-detail")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .size(px(40.))
                                                    .rounded_full()
                                                    .bg(rgb(if drawer_mode == Some(1) {
                                                        t.accent_soft
                                                    } else {
                                                        t.elevated
                                                    }))
                                                    .hover(|s| s.bg(rgb(t.card_hover)))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_base()
                                                    .text_color(rgb(if drawer_mode == Some(1) {
                                                        t.accent_text
                                                    } else {
                                                        t.ink
                                                    }))
                                                    .child("ⓘ"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(if drawer_mode == Some(1) {
                                                        t.accent_text
                                                    } else {
                                                        t.sub
                                                    }))
                                                    .child("详情"),
                                            )
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.toggle_discover_drawer(1, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("disc-dm")
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .size(px(40.))
                                                    .rounded_full()
                                                    .bg(rgb(if danmaku_on { 0x253b52 } else { t.elevated }))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_xs()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(rgb(if danmaku_on { 0x8fd0ff } else { t.sub }))
                                                    .child("弹"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(t.sub))
                                                    .child(if danmaku_on { "弹幕开" } else { "弹幕关" }),
                                            )
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.online.detail.danmaku_enabled =
                                                    !app.online.detail.danmaku_enabled;
                                                if !app.online.detail.danmaku_enabled
                                                    && let Some(emb) = &mut app.embedded
                                                {
                                                    emb.clear_danmaku();
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("disc-prev")
                                            .cursor_pointer()
                                            .size(px(36.))
                                            .rounded_full()
                                            .bg(rgb(t.elevated))
                                            .hover(|s| s.bg(rgb(t.card_hover)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(rgb(t.ink))
                                            .child("▲")
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.step_discover_story(-1, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("disc-next")
                                            .cursor_pointer()
                                            .size(px(36.))
                                            .rounded_full()
                                            .bg(rgb(t.elevated))
                                            .hover(|s| s.bg(rgb(t.card_hover)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(rgb(t.ink))
                                            .child("▼")
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.step_discover_story(1, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
            // Bottom unified sleek player control bar (52px, auto-hides after 3s idle during playback)
            .when(self.online.detail.controls_visible, |d| {
                d.child(self.player_control_bar(true, cx))
            })
    }

    /// Pure full-screen video stage (hides sidebar, header, and side panels; control bar auto-hides after 3s idle).
    pub fn fullscreen_player_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let is_discover = !self.online.detail.theater;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x050507))
            .child(div().flex_1().min_h_0().bg(rgb(0x050507)))
            .when(self.online.detail.controls_visible, |d| {
                d.child(self.player_control_bar(is_discover, cx))
            })
    }

    /// Unified "anti-AI-template" desktop player control bar (52px total: 14px progress hit-zone + 38px controls).
    /// Zero boxes, zero colored badges, zero 1px hard borders, monochrome 1.7px SVG icons, pure neutral black.
    fn player_control_bar(&self, is_discover: bool, cx: &Context<Self>) -> impl IntoElement {
        let st = &self.online.detail;
        let t = self.theme();
        let dark_bar = !is_discover || self.dark_mode || self.video_fullscreen;
        let bar_bg = if dark_bar { 0x09090b } else { t.bg };
        let bar_ink = if dark_bar { 0xffffff } else { t.ink };
        let bar_sub = if dark_bar { 0xa6a6b0 } else { t.sub };
        let bar_subtle = if dark_bar { 0x70707c } else { t.muted };
        let hover_bg = if dark_bar {
            rgba(0xffffff14)
        } else {
            rgba(0x0000000e)
        };
        let track_bg = if dark_bar { 0x26262b } else { t.elevated };
        let brand = 0xff4d3du32;

        let playing = st.is_playing;
        let buffering = st.buffering;
        let active_bar = st.progress_hovered || st.seeking;
        let cur = st.current_sec;
        let dur = st.duration_sec;
        let ratio = if dur > 0.1 {
            (cur / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let preview_info = st
            .hover_ratio
            .filter(|_| active_bar && dur > 0.1)
            .map(|r| (r.clamp(0.03, 0.94), super::clock((r as f64) * dur)));
        let cur_str = super::clock(cur);
        let dur_str = if buffering {
            format!(" / {}  ·  缓冲中", super::clock(dur))
        } else {
            format!(" / {}", super::clock(dur))
        };
        let danmaku_on = st.danmaku_enabled;
        let clean_on = self.online.discover.clean_screen;
        let auto_next = st.auto_next;
        let muted = st.muted;
        let rate = st.playback_rate;
        let rate_label = if (rate - 1.0).abs() < 0.05 {
            "倍速".to_string()
        } else if (rate - 1.5).abs() < 0.05 {
            "1.5×".to_string()
        } else if (rate - 2.0).abs() < 0.05 {
            "2.0×".to_string()
        } else {
            format!("{rate:.2}×")
        };
        let gravity_label = match st.gravity_mode {
            1 => "满屏",
            2 => "拉伸",
            _ => "适应",
        };
        let quality_label = match st.quality {
            Some(1080) => "1080P",
            Some(720) => "720P",
            Some(540) => "540P",
            Some(480) => "480P",
            _ => "原画",
        };
        let entity_for_canvas = cx.entity().clone();

        div()
            .id(if is_discover { "ctrl-bar-d" } else { "ctrl-bar-t" })
            .h(px(52.))
            .w_full()
            .flex_shrink_0()
            .bg(rgb(bar_bg))
            .flex()
            .flex_col()
            .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                app.online.detail.controls_hovered = *hovered;
                if *hovered {
                    app.online.detail.controls_visible = true;
                    if let Some(emb) = &app.embedded {
                        emb.touch_activity();
                    }
                }
                cx.notify();
            }))
            // 14px progress hit zone: 3px track (thumb hidden) -> 5px track + 12px thumb on hover/drag
            .child(
                div()
                    .id(if is_discover { "pbar-disc" } else { "pbar-th" })
                    .h(px(14.))
                    .w_full()
                    .px_4()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .relative()
                    .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                        app.online.detail.progress_hovered = *hovered;
                        if !hovered && !app.online.detail.seeking {
                            app.online.detail.hover_ratio = None;
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, ev: &MouseDownEvent, _, cx| {
                            if let Some(bounds) = app.online.detail.progress_bounds {
                                let w: f32 = bounds.size.width.into();
                                if w > 1.0 && app.online.detail.duration_sec > 0.1 {
                                    let rel_x: f32 = (ev.position.x - bounds.origin.x).into();
                                    let frac = (rel_x / w).clamp(0.0, 1.0);
                                    app.online.detail.seeking = true;
                                    app.online.detail.hover_ratio = Some(frac);
                                    app.online.detail.current_sec =
                                        (frac as f64) * app.online.detail.duration_sec;
                                    cx.notify();
                                }
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|app, ev: &MouseMoveEvent, _, cx| {
                        if let Some(bounds) = app.online.detail.progress_bounds {
                            let w: f32 = bounds.size.width.into();
                            if w > 1.0 && app.online.detail.duration_sec > 0.1 {
                                let rel_x: f32 = (ev.position.x - bounds.origin.x).into();
                                let frac = (rel_x / w).clamp(0.0, 1.0);
                                app.online.detail.hover_ratio = Some(frac);
                                if app.online.detail.seeking {
                                    app.online.detail.current_sec =
                                        (frac as f64) * app.online.detail.duration_sec;
                                }
                                cx.notify();
                            }
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, ev: &MouseUpEvent, _, cx| {
                            if app.online.detail.seeking {
                                app.online.detail.seeking = false;
                                if let Some(bounds) = app.online.detail.progress_bounds {
                                    let w: f32 = bounds.size.width.into();
                                    if w > 1.0 && app.online.detail.duration_sec > 0.1 {
                                        let rel_x: f32 = (ev.position.x - bounds.origin.x).into();
                                        let frac = (rel_x / w).clamp(0.0, 1.0) as f64;
                                        let target = frac * app.online.detail.duration_sec;
                                        app.online.detail.current_sec = target;
                                        if let Some(emb) = &mut app.embedded {
                                            emb.seek_to(target);
                                            emb.show_hud(
                                                &format!(
                                                    "{} / {}",
                                                    super::clock(target),
                                                    super::clock(app.online.detail.duration_sec)
                                                ),
                                                false,
                                            );
                                        }
                                    }
                                }
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(if active_bar { 5. } else { 3. }))
                            .rounded_full()
                            .bg(rgb(track_bg))
                            .child(
                                canvas(
                                    move |bounds, _, cx| {
                                        entity_for_canvas.update(cx, |app, _| {
                                            app.online.detail.progress_bounds = Some(bounds);
                                        });
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .size_full(),
                            )
                            .when_some(preview_info, |d, (hr, label)| {
                                d.child(
                                    div()
                                        .absolute()
                                        .left(relative(hr))
                                        .top(px(-26.))
                                        .px_2()
                                        .py(px(2.))
                                        .rounded_md()
                                        .bg(rgba(0x121214ee))
                                        .text_xs()
                                        .text_color(white())
                                        .child(label),
                                )
                            })
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(ratio))
                                    .rounded_full()
                                    .bg(rgb(brand))
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .when(active_bar, |d| {
                                        d.child(
                                            div()
                                                .size(px(12.))
                                                .rounded_full()
                                                .bg(white())
                                                .flex_shrink_0(),
                                        )
                                    }),
                            ),
                    ),
            )
            // 38px clean borderless control row
            .child(
                div()
                    .h(px(38.))
                    .w_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    // Left cluster: Filled Play/Pause, Next, Two-tone Mono Timecode, Danmaku SVG
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-play-d" } else { "ctrl-play-t" })
                                    .cursor_pointer()
                                    .size(px(30.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .child(
                                        svg()
                                            .path(if playing {
                                                "icons/pause.svg"
                                            } else {
                                                "icons/play.svg"
                                            })
                                            .size(px(18.))
                                            .text_color(rgb(bar_ink)),
                                    )
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if let Some(emb) = &mut app.embedded {
                                            emb.toggle_play_pause();
                                            let (p, c, d) = emb.playback_state();
                                            app.online.detail.is_playing = p;
                                            app.online.detail.current_sec = c;
                                            app.online.detail.duration_sec = d;
                                            emb.show_hud(
                                                if p { "▶ 播放" } else { "⏸ 已暂停" },
                                                false,
                                            );
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-next-d" } else { "ctrl-next-t" })
                                    .cursor_pointer()
                                    .size(px(30.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .child(
                                        svg()
                                            .path("icons/next.svg")
                                            .size(px(18.))
                                            .text_color(rgb(bar_ink)),
                                    )
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if is_discover {
                                            app.play_next_discover_episode(cx);
                                        } else {
                                            app.step_online_episode(1, cx);
                                        }
                                    })),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(bar_ink))
                                            .child(cur_str),
                                    )
                                    .child(div().text_color(rgb(bar_subtle)).child(dur_str)),
                            )
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-dm-d" } else { "ctrl-dm-t" })
                                    .cursor_pointer()
                                    .size(px(30.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .child(
                                        svg()
                                            .path("icons/danmaku.svg")
                                            .size(px(19.))
                                            .text_color(rgb(if danmaku_on {
                                                brand
                                            } else {
                                                bar_subtle
                                            })),
                                    )
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.online.detail.danmaku_enabled =
                                            !app.online.detail.danmaku_enabled;
                                        if let Some(emb) = &mut app.embedded {
                                            if !app.online.detail.danmaku_enabled {
                                                emb.clear_danmaku();
                                            }
                                            emb.show_hud(
                                                if app.online.detail.danmaku_enabled {
                                                    "弹幕已开启"
                                                } else {
                                                    "弹幕已关闭"
                                                },
                                                false,
                                            );
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    // Right cluster: Mini Auto-next, Mode-specific slot (Clean / Quality), Scale, Speed, Volume SVG, Fullscreen SVG
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-auto-d" } else { "ctrl-auto-t" })
                                    .cursor_pointer()
                                    .px_1()
                                    .py_1()
                                    .rounded_md()
                                    .hover(|s| s.bg(hover_bg))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(26.))
                                            .h(px(14.))
                                            .rounded_full()
                                            .p(px(2.))
                                            .bg(rgb(if auto_next { brand } else { track_bg }))
                                            .flex()
                                            .items_center()
                                            .when(auto_next, |d| d.justify_end())
                                            .child(div().size(px(10.)).rounded_full().bg(white())),
                                    )
                                    .child(div().text_xs().text_color(rgb(bar_sub)).child("连播"))
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.online.detail.auto_next = !app.online.detail.auto_next;
                                        cx.notify();
                                    })),
                            )
                            // Feed-only: Clean screen (`C`)
                            .when(is_discover, |d| {
                                d.child(
                                    div()
                                        .id("ctrl-clean-d")
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .hover(|s| s.bg(hover_bg))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            svg()
                                                .path("icons/clean.svg")
                                                .size(px(16.))
                                                .text_color(rgb(if clean_on {
                                                    brand
                                                } else {
                                                    bar_sub
                                                })),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(if clean_on {
                                                    brand
                                                } else {
                                                    bar_sub
                                                }))
                                                .child("清屏"),
                                        )
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.online.discover.clean_screen =
                                                !app.online.discover.clean_screen;
                                            if let Some(emb) = &mut app.embedded {
                                                if app.online.discover.clean_screen {
                                                    emb.clear_danmaku();
                                                }
                                                emb.update_overlay_visibility(
                                                    false,
                                                    app.online.discover.clean_screen,
                                                );
                                                emb.show_hud(
                                                    if app.online.discover.clean_screen {
                                                        "已开启清屏 (C)"
                                                    } else {
                                                        "已退出清屏"
                                                    },
                                                    false,
                                                );
                                            }
                                            cx.notify();
                                        })),
                                )
                            })
                            // Cinema-only: Quick quality selector right on control bar
                            .when(!is_discover, |d| {
                                d.child(
                                    div()
                                        .id("ctrl-qual-t")
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .hover(|s| s.bg(hover_bg).text_color(rgb(bar_ink)))
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(bar_sub))
                                        .child(quality_label)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            let next_q = match app.online.detail.quality {
                                                None => Some(1080),
                                                Some(1080) => Some(720),
                                                Some(720) => Some(540),
                                                Some(540) => Some(480),
                                                _ => None,
                                            };
                                            app.online.detail.quality = next_q;
                                            if let (Some(cur_ep), Some(det)) =
                                                (app.online.detail.active_ep, app.online.detail.detail.as_ref())
                                            {
                                                let title = if !det.meta.title.is_empty() {
                                                    det.meta.title.clone()
                                                } else {
                                                    det.episodes.title.clone()
                                                };
                                                if let Some(ep) = det
                                                    .episodes
                                                    .episodes
                                                    .iter()
                                                    .find(|e| e.vid_index == cur_ep)
                                                    .cloned()
                                                {
                                                    app.play_online_episode(
                                                        title,
                                                        ep.vid_index,
                                                        ep.vid,
                                                        Some(window.window_handle()),
                                                        cx,
                                                    );
                                                    return;
                                                }
                                            }
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-grav-d" } else { "ctrl-grav-t" })
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .hover(|s| s.bg(hover_bg).text_color(rgb(bar_ink)))
                                    .text_xs()
                                    .text_color(rgb(bar_sub))
                                    .child(gravity_label)
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.online.detail.gravity_mode =
                                            (app.online.detail.gravity_mode + 1) % 3;
                                        if let Some(emb) = &app.embedded {
                                            emb.set_gravity(app.online.detail.gravity_mode);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-rate-d" } else { "ctrl-rate-t" })
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .hover(|s| s.bg(hover_bg).text_color(rgb(bar_ink)))
                                    .text_xs()
                                    .text_color(rgb(if (rate - 1.0).abs() > 0.05 {
                                        brand
                                    } else {
                                        bar_sub
                                    }))
                                    .child(rate_label)
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        let next_rate = match app.online.detail.playback_rate {
                                            r if (r - 1.0).abs() < 0.05 => 1.25,
                                            r if (r - 1.25).abs() < 0.05 => 1.5,
                                            r if (r - 1.5).abs() < 0.05 => 2.0,
                                            r if (r - 2.0).abs() < 0.05 => 0.75,
                                            _ => 1.0,
                                        };
                                        app.online.detail.playback_rate = next_rate;
                                        if let Some(emb) = &mut app.embedded {
                                            emb.set_rate(next_rate);
                                            emb.show_hud(&format!("{next_rate}× 倍速"), false);
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-mute-d" } else { "ctrl-mute-t" })
                                    .cursor_pointer()
                                    .size(px(30.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .child(
                                        svg()
                                            .path(if muted {
                                                "icons/mute.svg"
                                            } else {
                                                "icons/volume.svg"
                                            })
                                            .size(px(18.))
                                            .text_color(rgb(if muted { brand } else { bar_sub })),
                                    )
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.online.detail.muted = !app.online.detail.muted;
                                        if let Some(emb) = &mut app.embedded {
                                            emb.set_muted(app.online.detail.muted);
                                            emb.show_hud(
                                                if app.online.detail.muted {
                                                    "已静音"
                                                } else {
                                                    "取消静音"
                                                },
                                                false,
                                            );
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id(if is_discover { "ctrl-fs-d" } else { "ctrl-fs-t" })
                                    .cursor_pointer()
                                    .size(px(30.))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(hover_bg))
                                    .child(
                                        svg()
                                            .path(if self.video_fullscreen {
                                                "icons/exit_fullscreen.svg"
                                            } else {
                                                "icons/fullscreen.svg"
                                            })
                                            .size(px(18.))
                                            .text_color(rgb(if self.video_fullscreen {
                                                brand
                                            } else {
                                                bar_sub
                                            })),
                                    )
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.video_fullscreen = !app.video_fullscreen;
                                        if let Some(emb) = &app.embedded {
                                            emb.set_fullscreen(app.video_fullscreen);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }

    fn history_view(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let ncols = Self::grid_cols(window);
        let hist = &self.online.history;
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(30.))
            .child(
                div()
                    .pt_6()
                    .pb_4()
                    .flex_shrink_0()
                    .flex()
                    .items_end()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.accent_text))
                                    .child("继续上次的精彩故事"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(t.ink))
                                            .child("最近观看"),
                                    )
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(ACCENT))
                                            .child("."),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.sub))
                                    .child(format!("共 {} 条观看记录", hist.len())),
                            )
                            .when(!hist.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("clear-drama-history")
                                        .cursor_pointer()
                                        .px_3()
                                        .py(px(5.))
                                        .rounded_lg()
                                        .bg(rgb(t.card_bg))
                                        .border_1()
                                        .border_color(rgb(t.border))
                                        .hover(|s| s.bg(rgb(t.card_hover)))
                                        .text_xs()
                                        .text_color(rgb(t.sub))
                                        .child("清空历史")
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            let _ = app.db.clear_drama_history();
                                            app.reload_drama_history(cx);
                                            cx.notify();
                                        })),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id("hist-grid")
                    .flex_1()
                    .min_h_0()
                    .pt_5()
                    .overflow_y_scroll()
                    .when(hist.is_empty(), |d| {
                        d.child(
                            div()
                                .py_12()
                                .text_center()
                                .text_color(rgb(t.sub))
                                .child("还没有观看记录，在发现页或剧集详情页播放后会自动记录在这里。"),
                        )
                    })
                    .children(hist.chunks(ncols).enumerate().map(|(r, row)| {
                        div()
                            .flex()
                            .gap_4()
                            .pb_5()
                            .children(row.iter().enumerate().map(|(c, item)| {
                                let idx = r * ncols + c;
                                let pic = self.online.covers.get(&item.cover).cloned();
                                let is_fav = self.db.is_drama_favorite(&item.series_id);
                                let sid = item.series_id.clone();
                                let title = item.title.clone();
                                let cover = item.cover.clone();
                                let ep_cnt = item.episode_cnt;
                                let last_ep = item.last_ep;
                                let last_vid = item.last_vid.clone();
                                let sid_fav = sid.clone();
                                let title_fav = title.clone();
                                let cover_fav = cover.clone();
                                div()
                                    .id(("hcard", idx))
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.open_series_and_play(
                                            sid.clone(),
                                            title.clone(),
                                            cover.clone(),
                                            last_ep,
                                            last_vid.clone(),
                                            Some(window.window_handle()),
                                            cx,
                                        );
                                    }))
                                    .child(
                                        div()
                                            .relative()
                                            .rounded_xl()
                                            .overflow_hidden()
                                            .bg(rgb(t.card_bg))
                                            .border_1()
                                            .border_color(rgb(t.border))
                                            .h(px(212.))
                                            .flex()
                                            .justify_center()
                                            .items_center()
                                            .when_some(pic, |d, p| {
                                                d.child(img(p).size_full().object_fit(ObjectFit::Cover))
                                            })
                                            .when(!self.online.covers.contains_key(&item.cover), |d| {
                                                d.child(div().text_xs().text_color(rgb(t.muted)).child("红果"))
                                            })
                                            .child(
                                                div()
                                                    .absolute()
                                                    .top_2()
                                                    .left_2()
                                                    .rounded_md()
                                                    .px_2()
                                                    .py(px(2.))
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .bg(rgba(0xe34534ee))
                                                    .text_color(white())
                                                    .child(format!("第 {last_ep} 集")),
                                            )
                                            .child(
                                                div()
                                                    .id(("hcard-fav", idx))
                                                    .absolute()
                                                    .top_2()
                                                    .right_2()
                                                    .size(px(28.))
                                                    .rounded_full()
                                                    .bg(rgba(0x101016bb))
                                                    .hover(|s| s.bg(rgba(0x101016ee)))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_xs()
                                                    .text_color(rgb(if is_fav {
                                                        t.accent_text
                                                    } else {
                                                        0xffffff
                                                    }))
                                                    .child(if is_fav { "♥" } else { "♡" })
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        cx.stop_propagation();
                                                        app.toggle_drama_favorite_item(
                                                            sid_fav.clone(),
                                                            title_fav.clone(),
                                                            cover_fav.clone(),
                                                            ep_cnt,
                                                            cx,
                                                        );
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .absolute()
                                                    .bottom_0()
                                                    .left_0()
                                                    .right_0()
                                                    .px_2()
                                                    .py_1()
                                                    .bg(rgba(0x0a0a0ecc))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .text_xs()
                                                    .child(
                                                        div().text_color(rgb(0xdcdce6)).child(
                                                            if ep_cnt > 0 {
                                                                format!("共 {ep_cnt} 集")
                                                            } else {
                                                                "继续观看".to_string()
                                                            },
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_color(rgb(0xff7a5c))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child("▶ 续播"),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .mt_1()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .text_color(rgb(t.ink))
                                            .hover(|s| s.text_color(rgb(t.accent_text)))
                                            .child(item.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .text_color(rgb(t.sub))
                                            .child(format!("上次看到第 {last_ep} 集 · 点击直接播放")),
                                    )
                            }))
                            .children((row.len()..ncols).map(|_| div().flex_1()))
                    })),
            )
    }

    fn favorites_view(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let ncols = Self::grid_cols(window);
        let favs = &self.online.favorites;
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(30.))
            .child(
                div()
                    .pt_6()
                    .pb_4()
                    .flex_shrink_0()
                    .flex()
                    .items_end()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.accent_text))
                                    .child("我的追剧书架"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(t.ink))
                                            .child("我的收藏"),
                                    )
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(ACCENT))
                                            .child("."),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.sub))
                            .child(format!("已收藏 {} 部短剧", favs.len())),
                    ),
            )
            .child(
                div()
                    .id("fav-grid")
                    .flex_1()
                    .min_h_0()
                    .pt_5()
                    .overflow_y_scroll()
                    .when(favs.is_empty(), |d| {
                        d.child(
                            div()
                                .py_12()
                                .text_center()
                                .text_color(rgb(t.sub))
                                .child("还没有收藏的短剧，点击任意卡片右上角心形按钮即可加入收藏。"),
                        )
                    })
                    .children(favs.chunks(ncols).enumerate().map(|(r, row)| {
                        div()
                            .flex()
                            .gap_4()
                            .pb_5()
                            .children(row.iter().enumerate().map(|(c, item)| {
                                let idx = r * ncols + c;
                                self.drama_card(
                                    ("fcard", idx),
                                    item.series_id.clone(),
                                    item.title.clone(),
                                    &item.cover,
                                    "追剧中".to_string(),
                                    item.episode_cnt,
                                    0.0,
                                    "点击继续追剧".to_string(),
                                    cx,
                                )
                            }))
                            .children((row.len()..ncols).map(|_| div().flex_1()))
                    })),
            )
    }

    fn grid_cols(window: &Window) -> usize {
        if window.viewport_size().width < px(1020.) {
            4
        } else if window.viewport_size().width >= px(1240.) {
            6
        } else {
            5
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn drama_card(
        &self,
        key: (&'static str, usize),
        series_id: String,
        title: String,
        cover: &str,
        badge: String,
        episode_cnt: u32,
        score: f64,
        subtitle: String,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme();
        let pic = self.online.covers.get(cover).cloned();
        let is_fav = self.db.is_drama_favorite(&series_id);
        let sid = series_id.clone();
        let prefill_title = title.clone();
        let prefill_cover = cover.to_string();
        let sid_fav = series_id;
        let title_fav = title.clone();
        let cover_fav = cover.to_string();

        div()
            .id(key)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, _, cx| {
                app.open_series(sid.clone(), prefill_title.clone(), prefill_cover.clone(), cx)
            }))
            .child(
                div()
                    .relative()
                    .rounded_xl()
                    .overflow_hidden()
                    .bg(rgb(t.card_bg))
                    .border_1()
                    .border_color(rgb(t.border))
                    .h(px(212.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .when_some(pic, |d, p| {
                        d.child(img(p).size_full().object_fit(ObjectFit::Cover))
                    })
                    .when(!self.online.covers.contains_key(cover), |d| {
                        d.child(div().text_xs().text_color(rgb(t.muted)).child("红果"))
                    })
                    .when(!badge.is_empty(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_2()
                                .left_2()
                                .rounded_md()
                                .px_2()
                                .py(px(2.))
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(rgba(0xe34534ee))
                                .text_color(white())
                                .child(badge),
                        )
                    })
                    .child(
                        div()
                            .id(("card-fav", key.1))
                            .absolute()
                            .top_2()
                            .right_2()
                            .size(px(28.))
                            .rounded_full()
                            .bg(rgba(0x101016bb))
                            .hover(|s| s.bg(rgba(0x101016ee)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(rgb(if is_fav { t.accent_text } else { t.ink }))
                            .child(if is_fav { "♥" } else { "♡" })
                            .on_click(cx.listener(move |app, _, _, cx| {
                                cx.stop_propagation();
                                app.toggle_drama_favorite_item(
                                    sid_fav.clone(),
                                    title_fav.clone(),
                                    cover_fav.clone(),
                                    episode_cnt,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .px_2()
                            .py_1()
                            .bg(rgba(0x0a0a0ecc))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(
                                div().text_color(rgb(0xdcdce6)).child(if episode_cnt > 0 {
                                    format!("共 {episode_cnt} 集")
                                } else {
                                    "热播中".to_string()
                                }),
                            )
                            .when(score > 0.0, |d| {
                                d.child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(t.gold))
                                        .child(format!("★ {score:.1}")),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .mt_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .text_color(rgb(t.ink))
                    .hover(|s| s.text_color(rgb(t.accent_text)))
                    .child(title),
            )
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(t.sub))
                    .child(subtitle),
            )
    }

    fn filter_value<'a>(f: &'a BrowseFilters, row_type: &str) -> &'a str {
        match row_type {
            "genre" => &f.genre,
            "category_dim_theme" => &f.theme,
            "category_dim_role" => &f.role,
            "category_dim_epoch" => &f.epoch,
            "sort" => &f.sort,
            "gender" => &f.gender,
            "online_time" => &f.online_time,
            "duration" => &f.duration,
            "creation_status" => &f.creation_status,
            _ => "",
        }
    }

    fn set_filter_value(f: &mut BrowseFilters, row_type: &str, val: String) {
        match row_type {
            "genre" => f.genre = val,
            "category_dim_theme" => f.theme = val,
            "category_dim_role" => f.role = val,
            "category_dim_epoch" => f.epoch = val,
            "sort" => f.sort = val,
            "gender" => f.gender = val,
            "online_time" => f.online_time = val,
            "duration" => f.duration = val,
            "creation_status" => f.creation_status = val,
            _ => {}
        }
    }

    fn row_label(row_type: &str) -> &'static str {
        match row_type {
            "category_dim_theme" => "主题",
            "category_dim_role" => "设定",
            "category_dim_epoch" => "背景",
            "gender" => "受众",
            "online_time" => "上新",
            "duration" => "集数",
            "creation_status" => "状态",
            _ => "筛选",
        }
    }

    fn browse_view(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let st = &self.online.browse;
        let ncols = Self::grid_cols(window);
        let genre_row = st.panel.iter().find(|r| r.row_type == "genre");
        let sort_row = st.panel.iter().find(|r| r.row_type == "sort");
        let filter_rows: Vec<&SelectorRow> = st
            .panel
            .iter()
            .filter(|r| {
                matches!(
                    r.row_type.as_str(),
                    "category_dim_theme"
                        | "category_dim_role"
                        | "category_dim_epoch"
                        | "gender"
                        | "online_time"
                )
            })
            .collect();

        // Collect active filter chips for the "已选条件" bar
        let mut active_chips: Vec<(String, String)> = Vec::new();
        for row in &filter_rows {
            let v = Self::filter_value(&st.filters, &row.row_type);
            if !v.is_empty()
                && let Some(item) = row.items.iter().find(|it| it.id == v)
            {
                active_chips.push((row.row_type.clone(), item.name.clone()));
            }
        }
        let has_active_filters = !active_chips.is_empty();

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(30.))
            // Header: eyebrow + title + collapse filter / search buttons
            .child(
                div()
                    .pt_5()
                    .pb_3()
                    .flex_shrink_0()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.accent_text))
                                    .child("每一种偏好，都有好故事"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(t.ink))
                                            .child("分类剧库"),
                                    )
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(ACCENT))
                                            .child("."),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("browse-toggle-flt")
                                    .cursor_pointer()
                                    .rounded_lg()
                                    .px_3()
                                    .py(px(6.))
                                    .bg(rgb(t.card_bg))
                                    .border_1()
                                    .border_color(rgb(t.border))
                                    .hover(|s| s.bg(rgb(t.card_hover)))
                                    .text_xs()
                                    .text_color(rgb(t.sub))
                                    .child(if st.filters_collapsed {
                                        "展开筛选 ▾"
                                    } else {
                                        "收起筛选 ▴"
                                    })
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.online.browse.filters_collapsed =
                                            !app.online.browse.filters_collapsed;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("browse-search-btn")
                                    .bg(rgb(ACCENT))
                                    .rounded_lg()
                                    .px_3()
                                    .py(px(6.))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(white())
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(0xc93629)))
                                    .child("全站搜索")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        let q = app.search.stringValue().to_string();
                                        app.run_search(q, true, cx);
                                    })),
                            ),
                    ),
            )
            // Genre underline tabs: 全部 / 真人剧 / 漫剧 / AI剧
            .when_some(genre_row, |d, row| {
                let current = st.filters.genre.clone();
                d.child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_6()
                        .pb_2()
                        .mb_3()
                        .border_b_1()
                        .border_color(rgb(t.border))
                        .child(
                            div()
                                .id("genre-all")
                                .cursor_pointer()
                                .pb_2()
                                .text_sm()
                                .when(current.is_empty(), |d| {
                                    d.font_weight(FontWeight::BOLD)
                                        .text_color(rgb(t.ink))
                                        .border_b_2()
                                        .border_color(rgb(ACCENT))
                                })
                                .when(!current.is_empty(), |d| {
                                    d.text_color(rgb(t.sub)).hover(|s| s.text_color(rgb(t.ink)))
                                })
                                .child("全部")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.online.browse.filters.genre.clear();
                                    app.load_browse(true, cx);
                                })),
                        )
                        .children(row.items.iter().enumerate().map(|(i, item)| {
                            let selected = current == item.id;
                            let val = item.id.clone();
                            div()
                                .id(("genre-tab", i))
                                .cursor_pointer()
                                .pb_2()
                                .text_sm()
                                .when(selected, |d| {
                                    d.font_weight(FontWeight::BOLD)
                                        .text_color(rgb(t.ink))
                                        .border_b_2()
                                        .border_color(rgb(ACCENT))
                                })
                                .when(!selected, |d| {
                                    d.text_color(rgb(t.sub)).hover(|s| s.text_color(rgb(t.ink)))
                                })
                                .child(item.name.clone())
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.online.browse.filters.genre = val.clone();
                                    app.load_browse(true, cx);
                                }))
                        })),
                )
            })
            // Dark rounded multi-row filter panel (collapsible)
            .when(!st.filters_collapsed && !filter_rows.is_empty(), |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .rounded_xl()
                        .bg(rgb(t.card_bg))
                        .border_1()
                        .border_color(rgb(t.border))
                        .px_4()
                        .py_3()
                        .mb_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(filter_rows.into_iter().enumerate().map(|(ri, row)| {
                            let current = Self::filter_value(&st.filters, &row.row_type).to_string();
                            let rtype = row.row_type.clone();
                            let rtype_all = rtype.clone();
                            let label = Self::row_label(&row.row_type);
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .overflow_x_hidden()
                                .child(
                                    div()
                                        .w(px(38.))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(rgb(t.muted))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .id(("flt-all", ri))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .px_2()
                                        .py(px(3.))
                                        .text_xs()
                                        .flex_shrink_0()
                                        .when(current.is_empty(), |d| {
                                            d.bg(rgb(t.accent_soft))
                                                .text_color(rgb(t.accent_text))
                                                .font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .when(!current.is_empty(), |d| {
                                            d.text_color(rgb(t.sub))
                                                .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                                        })
                                        .child("全部")
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            Self::set_filter_value(
                                                &mut app.online.browse.filters,
                                                &rtype_all,
                                                String::new(),
                                            );
                                            app.load_browse(true, cx);
                                        })),
                                )
                                .children(row.items.iter().take(13).enumerate().map(|(ii, item)| {
                                    let selected = current == item.id;
                                    let rtype_item = rtype.clone();
                                    let val = item.id.clone();
                                    div()
                                        .id(("flt", ri * 100 + ii))
                                        .rounded_md()
                                        .cursor_pointer()
                                        .px_2()
                                        .py(px(3.))
                                        .text_xs()
                                        .flex_shrink_0()
                                        .when(selected, |d| {
                                            d.bg(rgb(t.accent_soft))
                                                .text_color(rgb(t.accent_text))
                                                .font_weight(FontWeight::SEMIBOLD)
                                        })
                                        .when(!selected, |d| {
                                            d.text_color(rgb(t.sub))
                                                .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                                        })
                                        .child(item.name.clone())
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            Self::set_filter_value(
                                                &mut app.online.browse.filters,
                                                &rtype_item,
                                                val.clone(),
                                            );
                                            app.load_browse(true, cx);
                                        }))
                                }))
                        }))
                        .when(has_active_filters, |d| {
                            d.child(
                                div()
                                    .pt_2()
                                    .mt_1()
                                    .border_t_1()
                                    .border_color(rgb(t.border))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(t.muted))
                                                    .child("已选条件"),
                                            )
                                            .children(active_chips.into_iter().enumerate().map(
                                                |(ci, (rtype, name))| {
                                                    div()
                                                        .id(("chip-rm", ci))
                                                        .cursor_pointer()
                                                        .rounded_full()
                                                        .px_2()
                                                        .py(px(2.))
                                                        .bg(rgb(t.accent_soft))
                                                        .text_xs()
                                                        .text_color(rgb(t.accent_text))
                                                        .child(format!("{name} ×"))
                                                        .on_click(cx.listener(
                                                            move |app, _, _, cx| {
                                                                Self::set_filter_value(
                                                                    &mut app.online.browse.filters,
                                                                    &rtype,
                                                                    String::new(),
                                                                );
                                                                app.load_browse(true, cx);
                                                            },
                                                        ))
                                                },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("clear-filters")
                                            .cursor_pointer()
                                            .text_xs()
                                            .text_color(rgb(t.sub))
                                            .hover(|s| s.text_color(rgb(t.accent_text)))
                                            .child("清空条件")
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                let g = app.online.browse.filters.genre.clone();
                                                let s = app.online.browse.filters.sort.clone();
                                                app.online.browse.filters = BrowseFilters {
                                                    genre: g,
                                                    sort: s,
                                                    ..Default::default()
                                                };
                                                app.load_browse(true, cx);
                                            })),
                                    ),
                            )
                        }),
                )
            })
            // Sub-bar: "为你找到的好故事 · 已加载 N 部" + sort pills + refresh / load more
            .child(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.sub))
                            .child(if st.loading {
                                "正在从红果官方片库加载…".to_string()
                            } else if let Some(err) = &st.error {
                                err.clone()
                            } else {
                                format!("为你找到的好故事  ·  已加载 {} 部", st.items.len())
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when_some(sort_row, |d, row| {
                                let cur_sort = st.filters.sort.clone();
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .p(px(2.))
                                        .rounded_lg()
                                        .bg(rgb(t.card_bg))
                                        .border_1()
                                        .border_color(rgb(t.border))
                                        .children(row.items.iter().take(3).enumerate().map(
                                            |(si, item)| {
                                                let selected = cur_sort == item.id
                                                    || (cur_sort.is_empty() && si == 0);
                                                let val = item.id.clone();
                                                div()
                                                    .id(("bsort", si))
                                                    .cursor_pointer()
                                                    .rounded_md()
                                                    .px_2()
                                                    .py(px(3.))
                                                    .text_xs()
                                                    .when(selected, |d| {
                                                        d.bg(rgb(t.active_nav_bg))
                                                            .text_color(rgb(t.active_nav_text))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                    })
                                                    .when(!selected, |d| {
                                                        d.text_color(rgb(t.sub))
                                                            .hover(|s| s.text_color(rgb(t.ink)))
                                                    })
                                                    .child(item.name.clone())
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        app.online.browse.filters.sort = val.clone();
                                                        app.load_browse(true, cx);
                                                    }))
                                            },
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .id("browse-refresh")
                                    .cursor_pointer()
                                    .px_2()
                                    .py(px(4.))
                                    .rounded_md()
                                    .bg(rgb(t.card_bg))
                                    .border_1()
                                    .border_color(rgb(t.border))
                                    .hover(|s| s.bg(rgb(t.card_hover)))
                                    .text_xs()
                                    .text_color(rgb(t.sub))
                                    .child("刷新")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if !app.online.browse.loading {
                                            app.load_browse(true, cx);
                                        }
                                    })),
                            )
                            .when(st.has_more && !st.loading, |d| {
                                d.child(
                                    div()
                                        .id("browse-more")
                                        .cursor_pointer()
                                        .px_2()
                                        .py(px(4.))
                                        .rounded_md()
                                        .bg(rgb(t.elevated))
                                        .hover(|s| s.bg(rgb(t.card_hover)))
                                        .text_xs()
                                        .text_color(rgb(t.ink))
                                        .child("加载更多")
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.load_browse(false, cx);
                                        })),
                                )
                            }),
                    ),
            )
            // Poster grid
            .child(
                div()
                    .id(("browse-grid", st.generation))
                    .flex_1()
                    .min_h_0()
                    .pt_3()
                    .overflow_y_scroll()
                    .when(st.loading && st.items.is_empty(), |d| {
                        d.children((0..2usize).map(|_| {
                            div().flex().gap_4().pb_5().children((0..ncols).map(|_| {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(div().rounded_xl().bg(rgb(t.card_bg)).h(px(212.)))
                                    .child(div().rounded_md().bg(rgb(t.card_bg)).h(px(14.)).w(relative(0.75)))
                                    .child(div().rounded_md().bg(rgb(t.sidebar_bg)).h(px(11.)).w(relative(0.45)))
                            }))
                        }))
                    })
                    .children(st.items.chunks(ncols).enumerate().map(|(r, row)| {
                        div()
                            .flex()
                            .gap_4()
                            .pb_5()
                            .children(row.iter().enumerate().map(|(c, item)| {
                                let idx = r * ncols + c;
                                let sub = if !item.tags.is_empty() {
                                    item.tags
                                        .iter()
                                        .take(2)
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                } else if !item.heat_text.is_empty() {
                                    item.heat_text.clone()
                                } else {
                                    format!("共 {} 集", item.episode_cnt)
                                };
                                self.drama_card(
                                    ("bcard", idx),
                                    item.series_id.clone(),
                                    item.title.clone(),
                                    &item.cover,
                                    item.badge.clone(),
                                    item.episode_cnt,
                                    item.score,
                                    sub,
                                    cx,
                                )
                            }))
                            .children((row.len()..ncols).map(|_| div().flex_1()))
                    })),
            )
    }

    fn rank_card(&self, rank_idx: usize, item: &RankItem, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let rank_num = rank_idx + 1;
        let pic = self.online.covers.get(&item.cover).cloned();
        let is_fav = self.db.is_drama_favorite(&item.series_id);
        let sid = item.series_id.clone();
        let prefill_title = item.title.clone();
        let prefill_cover = item.cover.clone();
        let sid_fav = item.series_id.clone();
        let title_fav = item.title.clone();
        let cover_fav = item.cover.clone();
        let ep_cnt = item.episode_cnt;
        let rank_color = match rank_num {
            1 => 0xf2b949,
            2 => 0xd9a14a,
            3 => 0xc98a4b,
            _ => t.sub,
        };
        let tags_line = if !item.tags.is_empty() {
            item.tags
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ")
        } else {
            item.sub_title.clone()
        };

        div()
            .id(("rcard", rank_idx))
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .rounded_xl()
            .bg(rgb(t.card_bg))
            .border_1()
            .border_color(rgb(t.border))
            .hover(|s| s.bg(rgb(t.card_hover)))
            .p_3()
            .flex()
            .gap_3()
            .on_click(cx.listener(move |app, _, _, cx| {
                app.open_series(sid.clone(), prefill_title.clone(), prefill_cover.clone(), cx)
            }))
            // Left big rank number
            .child(
                div()
                    .w(px(34.))
                    .flex_shrink_0()
                    .pt_1()
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(rank_color))
                    .child(format!("{rank_num:02}")),
            )
            // Portrait poster
            .child(
                div()
                    .relative()
                    .w(px(92.))
                    .h(px(128.))
                    .flex_shrink_0()
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(rgb(t.elevated))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(pic, |d, p| {
                        d.child(img(p).size_full().object_fit(ObjectFit::Cover))
                    })
                    .when(!self.online.covers.contains_key(&item.cover), |d| {
                        d.child(div().text_xs().text_color(rgb(t.muted)).child("红果"))
                    })
                    .when(item.episode_cnt > 0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .px_1()
                                .py(px(2.))
                                .bg(rgba(0x0a0a0ecc))
                                .text_xs()
                                .text_color(rgb(0xdcdce6))
                                .text_center()
                                .child(format!("共 {} 集", item.episode_cnt)),
                        )
                    }),
            )
            // Right rich metadata column
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::BOLD)
                                            .text_sm()
                                            .text_color(rgb(t.ink))
                                            .truncate()
                                            .child(item.title.clone()),
                                    )
                                    .when(!item.season.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .rounded_md()
                                                .px_1()
                                                .bg(rgb(t.elevated))
                                                .text_xs()
                                                .text_color(rgb(t.sub))
                                                .child(item.season.clone()),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id(("rfav", rank_idx))
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .size(px(26.))
                                    .rounded_full()
                                    .bg(rgb(t.elevated))
                                    .hover(|s| s.bg(rgb(t.accent_soft)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(rgb(if is_fav { t.accent_text } else { t.sub }))
                                    .child(if is_fav { "♥" } else { "♡" })
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        cx.stop_propagation();
                                        app.toggle_drama_favorite_item(
                                            sid_fav.clone(),
                                            title_fav.clone(),
                                            cover_fav.clone(),
                                            ep_cnt,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .when(!item.rec_text.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.accent_text))
                                .truncate()
                                .child(format!("▲  {}", item.rec_text)),
                        )
                    })
                    .when(!tags_line.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.sub))
                                .truncate()
                                .child(tags_line),
                        )
                    })
                    .when(!item.description.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.muted))
                                .h(px(32.))
                                .overflow_hidden()
                                .child(item.description.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_1()
                            .when(item.score > 0.0, |d| {
                                d.child(
                                    div()
                                        .rounded_md()
                                        .px_2()
                                        .py(px(2.))
                                        .bg(rgb(t.badge_gold_bg))
                                        .text_xs()
                                        .text_color(rgb(t.gold))
                                        .child(format!("★ {:.1}", item.score)),
                                )
                            })
                            .children(item.secondary_infos.iter().take(2).map(|info| {
                                div()
                                    .rounded_md()
                                    .px_2()
                                    .py(px(2.))
                                    .bg(rgb(t.elevated))
                                    .text_xs()
                                    .text_color(rgb(t.sub))
                                    .child(info.clone())
                            })),
                    ),
            )
    }

    fn rank_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let st = &self.online.rank;
        let subs = st
            .tabs
            .get(st.tab_idx)
            .map(|t| t.subs.clone())
            .unwrap_or_default();

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(30.))
            .child(
                div()
                    .pt_5()
                    .pb_3()
                    .flex_shrink_0()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.gold))
                                    .child("★  红果榜单 · 发现正在被喜爱的故事"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(t.ink))
                                            .child("热播排行榜"),
                                    )
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(ACCENT))
                                            .child("."),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("rank-refresh")
                            .cursor_pointer()
                            .px_3()
                            .py(px(6.))
                            .rounded_lg()
                            .bg(rgb(t.card_bg))
                            .border_1()
                            .border_color(rgb(t.border))
                            .hover(|s| s.bg(rgb(t.card_hover)))
                            .text_xs()
                            .text_color(rgb(t.sub))
                            .child("刷新榜单")
                            .on_click(cx.listener(|app, _, _, cx| {
                                if !app.online.rank.loading {
                                    app.load_rank(true, cx);
                                }
                            })),
                    ),
            )
            // Dark card hosting primary underline tabs + pill sub-boards
            .child(
                div()
                    .flex_shrink_0()
                    .rounded_xl()
                    .bg(rgb(t.card_bg))
                    .border_1()
                    .border_color(rgb(t.border))
                    .px_4()
                    .py_3()
                    .mb_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_5()
                            .border_b_1()
                            .border_color(rgb(t.border))
                            .pb_2()
                            .children(st.tabs.iter().enumerate().map(|(i, tab)| {
                                let active = i == st.tab_idx;
                                div()
                                    .id(("rtab", i))
                                    .cursor_pointer()
                                    .pb_1()
                                    .text_sm()
                                    .when(active, |d| {
                                        d.font_weight(FontWeight::BOLD)
                                            .text_color(rgb(t.ink))
                                            .border_b_2()
                                            .border_color(rgb(ACCENT))
                                    })
                                    .when(!active, |d| {
                                        d.text_color(rgb(t.sub)).hover(|s| s.text_color(rgb(t.ink)))
                                    })
                                    .child(tab.name.clone())
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.online.rank.tab_idx = i;
                                        app.online.rank.sub_idx = 0;
                                        app.load_rank(true, cx);
                                    }))
                            })),
                    )
                    .when(!subs.is_empty(), |d| {
                        d.child(div().flex().flex_wrap().gap_2().children(
                            subs.iter().enumerate().map(|(i, sub)| {
                                let active = i == st.sub_idx;
                                div()
                                    .id(("rsub", i))
                                    .rounded_full()
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .text_xs()
                                    .when(active, |d| {
                                        d.bg(rgb(ACCENT))
                                            .text_color(white())
                                            .font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .when(!active, |d| {
                                        d.bg(rgb(t.elevated))
                                            .text_color(rgb(t.sub))
                                            .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                                    })
                                    .child(sub.name.clone())
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.online.rank.sub_idx = i;
                                        app.load_rank(true, cx);
                                    }))
                            }),
                        ))
                    }),
            )
            .child(
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .text_color(rgb(t.sub))
                    .child(if st.loading {
                        "正在加载红果官方排行榜…".to_string()
                    } else if let Some(err) = &st.error {
                        err.clone()
                    } else {
                        format!("共 {} 部上榜好剧", st.items.len())
                    })
                    .when(st.has_more && !st.loading, |d| {
                        d.child(
                            div()
                                .id("rank-more")
                                .cursor_pointer()
                                .text_color(rgb(t.accent_text))
                                .child("加载更多")
                                .on_click(cx.listener(|app, _, _, cx| app.load_rank(false, cx))),
                        )
                    }),
            )
            // 2-column horizontal rich rank cards
            .child(
                div()
                    .id(("rank-grid", st.generation))
                    .flex_1()
                    .min_h_0()
                    .pt_2()
                    .overflow_y_scroll()
                    .children(st.items.chunks(2).enumerate().map(|(r, pair)| {
                        div()
                            .flex()
                            .gap_4()
                            .pb_4()
                            .children(pair.iter().enumerate().map(|(c, item)| {
                                self.rank_card(r * 2 + c, item, cx)
                            }))
                            .when(pair.len() == 1, |d| d.child(div().flex_1()))
                    })),
            )
    }

    fn search_view(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let st = &self.online.search;
        let ncols = Self::grid_cols(window);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(30.))
            .child(
                div()
                    .pt_5()
                    .pb_3()
                    .flex_shrink_0()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.accent_text))
                                    .child("全站片库精准检索"),
                            )
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(t.ink))
                                    .child(if st.keyword.is_empty() {
                                        "全站搜索".to_string()
                                    } else {
                                        format!("搜索：{}", st.keyword)
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("do-search")
                            .bg(rgb(ACCENT))
                            .rounded_lg()
                            .px_4()
                            .py(px(6.))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(white())
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0xc93629)))
                            .child("搜索")
                            .on_click(cx.listener(|app, _, _, cx| {
                                let q = app.search.stringValue().to_string();
                                app.run_search(q, true, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .h(px(36.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .text_xs()
                    .text_color(rgb(t.sub))
                    .child(if st.loading {
                        "正在搜索红果官方片库…".to_string()
                    } else if let Some(err) = &st.error {
                        err.clone()
                    } else if st.keyword.is_empty() {
                        "在右上角搜索框输入剧名或演员，按回车搜索。".to_string()
                    } else {
                        format!("找到 {} 部剧集", st.items.len())
                    })
                    .when(st.has_more && !st.loading, |d| {
                        let kw = st.keyword.clone();
                        d.child(
                            div()
                                .id("search-more")
                                .text_color(rgb(t.accent_text))
                                .cursor_pointer()
                                .child("加载更多")
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.run_search(kw.clone(), false, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .id(("search-grid", st.generation))
                    .flex_1()
                    .min_h_0()
                    .pt_4()
                    .overflow_y_scroll()
                    .children(st.items.chunks(ncols).enumerate().map(|(r, row)| {
                        div()
                            .flex()
                            .gap_4()
                            .pb_5()
                            .children(row.iter().enumerate().map(|(c, item)| {
                                let idx = r * ncols + c;
                                self.drama_card(
                                    ("scard", idx),
                                    item.series_id.clone(),
                                    item.title.clone(),
                                    &item.cover,
                                    String::new(),
                                    item.episode_cnt,
                                    0.0,
                                    format!("共 {} 集", item.episode_cnt),
                                    cx,
                                )
                            }))
                            .children((row.len()..ncols).map(|_| div().flex_1()))
                    })),
            )
    }

    fn detail_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let st = &self.online.detail;
        let breadcrumb_tag = st
            .detail
            .as_ref()
            .and_then(|d| d.meta.tags.first().cloned())
            .unwrap_or_else(|| "精选短剧".to_string());
        let breadcrumb_title = st
            .detail
            .as_ref()
            .map(|d| {
                if !d.meta.title.is_empty() {
                    d.meta.title.clone()
                } else {
                    d.episodes.title.clone()
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| st.prefill_title.clone());
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(28.))
            .child(
                div()
                    .h(px(68.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(rgb(t.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .child(
                                div()
                                    .id("detail-back")
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .px_3()
                                    .py(px(5.))
                                    .rounded_lg()
                                    .bg(rgb(t.card_bg))
                                    .border_1()
                                    .border_color(rgb(t.border))
                                    .hover(|s| s.bg(rgb(t.card_hover)))
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(t.ink))
                                    .child("← 返回列表")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.close_series();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .text_xs()
                                    .child(div().text_color(rgb(t.muted)).child(format!("首页 / {breadcrumb_tag} /")))
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(t.ink))
                                            .child(format!("《{breadcrumb_title}》")),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .gap_1()
                            .child(div().text_xs().text_color(rgb(t.muted)).mr_2().child("清晰度"))
                            .children(QUALITIES.iter().enumerate().map(|(i, (val, label))| {
                                let selected = st.quality == *val;
                                let v = *val;
                                let text = if val.is_none() { "自动 (1080P)" } else { *label };
                                div()
                                    .id(("qual", i))
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_2()
                                    .py(px(4.))
                                    .text_xs()
                                    .when(selected, |d| {
                                        d.bg(rgb(t.accent))
                                            .text_color(white())
                                            .font_weight(FontWeight::SEMIBOLD)
                                    })
                                    .when(!selected, |d| {
                                        d.bg(rgb(t.card_bg))
                                            .border_1()
                                            .border_color(rgb(t.border))
                                            .text_color(rgb(t.sub))
                                            .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                                    })
                                    .child(text)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        app.online.detail.quality = v;
                                        cx.notify();
                                    }))
                            })),
                    ),
            )
            .when(st.loading, |d| {
                let pic = self.online.covers.get(&st.prefill_cover).cloned();
                let prefill_title = if st.prefill_title.is_empty() {
                    "正在加载…".to_string()
                } else {
                    st.prefill_title.clone()
                };
                d.child(
                    div()
                        .flex_1()
                        .py_5()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .child(
                            div()
                                .flex()
                                .gap_6()
                                .pb_5()
                                .border_b_1()
                                .border_color(rgb(t.border))
                                .child(
                                    div()
                                        .w(px(148.))
                                        .h(px(208.))
                                        .flex_shrink_0()
                                        .rounded_xl()
                                        .overflow_hidden()
                                        .bg(rgb(t.card_bg))
                                        .when_some(pic, |d, p| {
                                            d.child(img(p).size_full().object_fit(ObjectFit::Cover))
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap_3()
                                        .child(
                                            div()
                                                .text_2xl()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(t.ink))
                                                .child(prefill_title),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(t.sub))
                                                .child("正在获取剧集简介与完整选集…"),
                                        )
                                        .child(div().rounded_md().bg(rgb(t.card_bg)).h(px(14.)).w(relative(0.85)))
                                        .child(div().rounded_md().bg(rgb(t.sidebar_bg)).h(px(14.)).w(relative(0.65))),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children((0..20).map(|_| {
                                    div().w(px(72.)).h(px(36.)).rounded_lg().bg(rgb(t.card_bg))
                                })),
                        ),
                )
            })
            .when_some(st.error.clone(), |d, err| {
                d.child(div().pt_8().text_sm().text_color(rgb(ACCENT)).child(err))
            })
            .when_some(st.detail.as_ref(), |d, detail| {
                let cov_url = if !detail.meta.cover.is_empty() {
                    &detail.meta.cover
                } else {
                    &detail.episodes.cover
                };
                let pic = self.online.covers.get(cov_url).cloned();
                let title = if !detail.meta.title.is_empty() {
                    detail.meta.title.clone()
                } else {
                    detail.episodes.title.clone()
                };
                let hist_hit = self
                    .online
                    .history
                    .iter()
                    .find(|h| h.series_id == detail.meta.series_id);
                let resume_ep = hist_hit
                    .and_then(|h| {
                        detail
                            .episodes
                            .episodes
                            .iter()
                            .find(|e| e.vid_index == h.last_ep || (!h.last_vid.is_empty() && e.vid == h.last_vid))
                            .cloned()
                    })
                    .or_else(|| detail.episodes.episodes.first().cloned());
                let is_resume = hist_hit.is_some();
                let title_for_first = title.clone();

                let is_fav = self.db.is_drama_favorite(&detail.meta.series_id);
                let detail_tab = st.detail_tab;
                let reviews_total = if st.reviews_total > 0 {
                    st.reviews_total
                } else {
                    st.reviews.len() as i64
                };

                let resume_idx = resume_ep.as_ref().map(|e| e.vid_index).unwrap_or(1);
                let title_for_hero = title.clone();
                let ep_for_hero = resume_ep.clone();
                let auto_next = st.auto_next;

                d.child(
                    div()
                        .id(("detail-scroll", st.generation))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .py_5()
                        .child(
                            div()
                                .flex()
                                .gap_6()
                                .pb_5()
                                .border_b_1()
                                .border_color(rgb(t.border))
                                // Left 16:9 dark video preview stage card (click to play immediately)
                                .child(
                                    div()
                                        .id("detail-hero-stage")
                                        .cursor_pointer()
                                        .relative()
                                        .w(px(360.))
                                        .h(px(206.))
                                        .flex_shrink_0()
                                        .rounded_xl()
                                        .overflow_hidden()
                                        .bg(rgb(0x0b0b0f))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when_some(pic, |d, p| {
                                            d.child(img(p).h_full().object_fit(ObjectFit::Contain))
                                        })
                                        .child(
                                            div()
                                                .absolute()
                                                .top_2()
                                                .left_3()
                                                .px_2()
                                                .py(px(2.))
                                                .rounded_md()
                                                .bg(rgba(0x00000088))
                                                .text_xs()
                                                .text_color(rgb(0xe8e8f0))
                                                .child(format!("第 {resume_idx} 集 · 1080P 超清")),
                                        )
                                        .child(
                                            div()
                                                .absolute()
                                                .bottom_0()
                                                .left_0()
                                                .right_0()
                                                .h(px(34.))
                                                .px_3()
                                                .bg(rgba(0x000000a8))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .text_xs()
                                                .text_color(white())
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            svg()
                                                                .path("icons/play.svg")
                                                                .size(px(14.))
                                                                .text_color(white()),
                                                        )
                                                        .child(if is_resume {
                                                            format!("点击继续播放第 {resume_idx} 集")
                                                        } else {
                                                            "点击立即播放".to_string()
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(rgb(0xb0b0be))
                                                        .child("全屏剧场"),
                                                ),
                                        )
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            if let Some(ep) = &ep_for_hero {
                                                app.play_online_episode(
                                                    title_for_hero.clone(),
                                                    ep.vid_index,
                                                    ep.vid.clone(),
                                                    Some(window.window_handle()),
                                                    cx,
                                                );
                                            }
                                        })),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_3()
                                                        .child(
                                                            div()
                                                                .text_2xl()
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_color(rgb(t.ink))
                                                                .child(title.clone()),
                                                        )
                                                        .when(!st.reviews_score.is_empty(), |d| {
                                                            d.child(
                                                                div()
                                                                    .rounded_md()
                                                                    .px_2()
                                                                    .py(px(3.))
                                                                    .bg(rgb(t.badge_gold_bg))
                                                                    .text_color(rgb(t.gold))
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .child(format!("★ {} 分", st.reviews_score)),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(t.sub))
                                                        .child(format!(
                                                            "共 {} 集 · {}   |   {}",
                                                            detail.episodes.episodes.len(),
                                                            if detail.meta.series_status == 1 {
                                                                "已完结"
                                                            } else {
                                                                "连载中"
                                                            },
                                                            detail.meta.tags.join(" · ")
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .text_color(rgb(t.text_body))
                                                        .max_h(px(88.))
                                                        .overflow_hidden()
                                                        .child(detail.meta.intro.clone()),
                                                ),
                                        )
                                        .when_some(resume_ep, |d, ep| {
                                            let play_label = if is_resume {
                                                format!("▶  继续播放 第 {} 集", ep.vid_index)
                                            } else {
                                                format!("▶  立即播放 第 {} 集", ep.vid_index)
                                            };
                                            d.child(
                                                div()
                                                    .mt_2()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_3()
                                                            .child(
                                                                div()
                                                                    .id("play-ep1")
                                                                    .rounded_lg()
                                                                    .bg(rgb(t.accent))
                                                                    .hover(|s| s.bg(rgb(0xe0264a)))
                                                                    .text_color(white())
                                                                    .px_5()
                                                                    .py_2()
                                                                    .text_sm()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .cursor_pointer()
                                                                    .child(play_label)
                                                                    .on_click(cx.listener(move |app, _, window, cx| {
                                                                        app.play_online_episode(
                                                                            title_for_first.clone(),
                                                                            ep.vid_index,
                                                                            ep.vid.clone(),
                                                                            Some(window.window_handle()),
                                                                            cx,
                                                                        );
                                                                    })),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id("detail-fav")
                                                                    .rounded_lg()
                                                                    .px_4()
                                                                    .py_2()
                                                                    .text_sm()
                                                                    .cursor_pointer()
                                                                    .when(is_fav, |d| {
                                                                        d.bg(rgb(t.accent_soft))
                                                                            .text_color(rgb(t.accent_text))
                                                                            .font_weight(FontWeight::SEMIBOLD)
                                                                    })
                                                                    .when(!is_fav, |d| {
                                                                        d.bg(rgb(t.card_bg))
                                                                            .border_1()
                                                                            .border_color(rgb(t.border))
                                                                            .text_color(rgb(t.ink))
                                                                            .hover(|s| s.bg(rgb(t.card_hover)))
                                                                    })
                                                                    .child(if is_fav {
                                                                        "♥  已收藏"
                                                                    } else {
                                                                        "♡  收藏追剧"
                                                                    })
                                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                                        app.toggle_current_series_favorite(cx);
                                                                    })),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("detail-autonext")
                                                            .cursor_pointer()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(rgb(t.sub))
                                                                    .child("自动连播"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .w(px(30.))
                                                                    .h(px(16.))
                                                                    .rounded_full()
                                                                    .p(px(2.))
                                                                    .bg(rgb(if auto_next {
                                                                        t.accent
                                                                    } else {
                                                                        t.border
                                                                    }))
                                                                    .flex()
                                                                    .items_center()
                                                                    .when(auto_next, |d| d.justify_end())
                                                                    .child(
                                                                        div()
                                                                            .size(px(12.))
                                                                            .rounded_full()
                                                                            .bg(white()),
                                                                    ),
                                                            )
                                                            .on_click(cx.listener(|app, _, _, cx| {
                                                                app.online.detail.auto_next =
                                                                    !app.online.detail.auto_next;
                                                                cx.notify();
                                                            })),
                                                    ),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .pt_4()
                                .pb_3()
                                .flex()
                                .items_center()
                                .gap_6()
                                .child(
                                    div()
                                        .id("dtab-eps")
                                        .cursor_pointer()
                                        .pb_2()
                                        .text_sm()
                                        .when(detail_tab == 0, |d| {
                                            d.font_weight(FontWeight::BOLD)
                                                .text_color(rgb(t.ink))
                                                .border_b_2()
                                                .border_color(rgb(t.accent))
                                        })
                                        .when(detail_tab != 0, |d| d.text_color(rgb(t.sub)))
                                        .child(format!("选集（共 {} 集）", detail.episodes.episodes.len()))
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.online.detail.detail_tab = 0;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .id("dtab-reviews")
                                        .cursor_pointer()
                                        .pb_2()
                                        .text_sm()
                                        .when(detail_tab == 1, |d| {
                                            d.font_weight(FontWeight::BOLD)
                                                .text_color(rgb(t.ink))
                                                .border_b_2()
                                                .border_color(rgb(t.accent))
                                        })
                                        .when(detail_tab != 1, |d| d.text_color(rgb(t.sub)))
                                        .child(format!("剧评与评论区（{reviews_total}）"))
                                        .on_click(cx.listener(|app, _, _, cx| {
                                            app.online.detail.detail_tab = 1;
                                            if app.online.detail.reviews.is_empty()
                                                && !app.online.detail.reviews_loading
                                            {
                                                app.load_series_reviews(true, cx);
                                            }
                                            cx.notify();
                                        })),
                                ),
                        )
                        .when(detail_tab == 0, |d| {
                            let all_eps = &detail.episodes.episodes;
                            let total_eps = all_eps.len();
                            let num_chunks = total_eps.div_ceil(50).max(1);
                            let cur_chunk = st.ep_chunk.min(num_chunks - 1);
                            let start = cur_chunk * 50;
                            let end = (start + 50).min(total_eps);
                            let page_eps = &all_eps[start..end];
                            let watched_ep = st.active_ep.or(if is_resume { Some(resume_idx) } else { None });

                            d.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    // 50-episode range pills (1-50, 51-100, ...)
                                    .when(num_chunks > 1, |d| {
                                        d.child(div().flex().flex_wrap().gap_2().children(
                                            (0..num_chunks).map(|ci| {
                                                let s = ci * 50 + 1;
                                                let e = ((ci + 1) * 50).min(total_eps);
                                                let active = ci == cur_chunk;
                                                div()
                                                    .id(("ep-chunk", ci))
                                                    .cursor_pointer()
                                                    .rounded_full()
                                                    .px_3()
                                                    .py(px(4.))
                                                    .text_xs()
                                                    .when(active, |d| {
                                                        d.bg(rgb(t.accent))
                                                            .text_color(white())
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                    })
                                                    .when(!active, |d| {
                                                        d.bg(rgb(t.card_bg))
                                                            .border_1()
                                                            .border_color(rgb(t.border))
                                                            .text_color(rgb(t.sub))
                                                            .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                                                    })
                                                    .child(format!("{s}-{e}"))
                                                    .on_click(cx.listener(move |app, _, _, cx| {
                                                        app.online.detail.ep_chunk = ci;
                                                        cx.notify();
                                                    }))
                                            }),
                                        ))
                                    })
                                    // Clean 8-column responsive episode grid with watched / current badges
                                    .child(div().flex().flex_col().gap_2().children(
                                        page_eps.chunks(8).map(|row| {
                                            div()
                                                .flex()
                                                .gap_2()
                                                .children(row.iter().map(|ep| {
                                                    let idx = ep.vid_index;
                                                    let vid = ep.vid.clone();
                                                    let ep_title = title.clone();
                                                    let is_cur = watched_ep == Some(idx);
                                                    let is_watched = watched_ep.is_some_and(|w| idx < w);
                                                    div()
                                                        .id(("ep-btn", idx as usize))
                                                        .flex_1()
                                                        .h(px(48.))
                                                        .rounded_lg()
                                                        .flex()
                                                        .flex_col()
                                                        .items_center()
                                                        .justify_center()
                                                        .gap(px(2.))
                                                        .cursor_pointer()
                                                        .when(is_cur, |d| {
                                                            d.bg(rgb(t.accent_soft))
                                                                .border_1()
                                                                .border_color(rgb(t.accent))
                                                                .text_color(rgb(t.accent_text))
                                                        })
                                                        .when(!is_cur, |d| {
                                                            d.bg(rgb(t.card_bg))
                                                                .border_1()
                                                                .border_color(rgb(t.border))
                                                                .text_color(rgb(if is_watched {
                                                                    t.sub
                                                                } else {
                                                                    t.ink
                                                                }))
                                                                .hover(|s| s.bg(rgb(t.card_hover)))
                                                        })
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(if is_cur {
                                                                    FontWeight::SEMIBOLD
                                                                } else {
                                                                    FontWeight::MEDIUM
                                                                })
                                                                .child(format!("第 {idx} 集")),
                                                        )
                                                        .when(is_cur || is_watched, |d| {
                                                            d.child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(rgb(if is_cur {
                                                                        t.accent_text
                                                                    } else {
                                                                        t.muted
                                                                    }))
                                                                    .child(if is_cur {
                                                                        "上次观看"
                                                                    } else {
                                                                        "已看"
                                                                    }),
                                                            )
                                                        })
                                                        .on_click(cx.listener(
                                                            move |app, _, window, cx| {
                                                                app.play_online_episode(
                                                                    ep_title.clone(),
                                                                    idx,
                                                                    vid.clone(),
                                                                    Some(window.window_handle()),
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                }))
                                                .children((row.len()..8).map(|_| div().flex_1()))
                                        }),
                                    )),
                            )
                        })
                        .when(detail_tab == 1, |d| {
                            d.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .when(!st.reviews_tags.is_empty(), |d| {
                                        d.child(div().flex().flex_wrap().gap_2().children(
                                            st.reviews_tags.iter().take(8).map(|tag| {
                                                div()
                                                    .rounded_full()
                                                    .bg(rgb(t.elevated))
                                                    .px_3()
                                                    .py_1()
                                                    .text_xs()
                                                    .text_color(rgb(t.ink))
                                                    .child(format!("{} {}", tag.tag_name, tag.count))
                                            }),
                                        ))
                                    })
                                    .when(st.reviews_loading && st.reviews.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .py_4()
                                                .text_xs()
                                                .text_color(rgb(t.sub))
                                                .child("正在加载官方剧评…"),
                                        )
                                    })
                                    .when(!st.reviews_loading && st.reviews.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .py_4()
                                                .text_xs()
                                                .text_color(rgb(t.sub))
                                                .child("暂无剧评"),
                                        )
                                    })
                                    .children(st.reviews.iter().enumerate().map(|(i, c)| {
                                        let cid = c.comment_id.clone();
                                        let liked = st.liked_comments.contains(&cid);
                                        let likes = c.digg_count + i64::from(liked);
                                        div()
                                            .p_3()
                                            .rounded_xl()
                                            .bg(rgb(t.card_bg))
                                            .border_1()
                                            .border_color(rgb(t.border))
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(rgb(t.ink))
                                                                    .child(if c.user_name.is_empty() {
                                                                        "红果剧友".to_string()
                                                                    } else {
                                                                        c.user_name.clone()
                                                                    }),
                                                            )
                                                            .when(!c.score.is_empty(), |d| {
                                                                d.child(
                                                                    div()
                                                                        .text_xs()
                                                                        .text_color(rgb(t.gold))
                                                                        .child(format!("★ {}分", c.score)),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(("rev-like", i))
                                                            .cursor_pointer()
                                                            .text_xs()
                                                            .text_color(rgb(if liked {
                                                                ACCENT
                                                            } else {
                                                                t.sub
                                                            }))
                                                            .child(format!(
                                                                "{} {likes}",
                                                                if liked { "♥" } else { "♡" }
                                                            ))
                                                            .on_click(cx.listener(
                                                                move |app, _, _, cx| {
                                                                    if !app
                                                                        .online
                                                                        .detail
                                                                        .liked_comments
                                                                        .remove(&cid)
                                                                    {
                                                                        app.online
                                                                            .detail
                                                                            .liked_comments
                                                                            .insert(cid.clone());
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(rgb(t.text_body))
                                                    .child(c.text.clone()),
                                            )
                                    }))
                                    .when(st.reviews_has_more && !st.reviews_loading, |d| {
                                        d.child(
                                            div()
                                                .id("rev-more")
                                                .cursor_pointer()
                                                .py_2()
                                                .text_center()
                                                .text_xs()
                                                .text_color(rgb(ACCENT))
                                                .child("加载更多剧评")
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    app.load_series_reviews(false, cx);
                                                })),
                                        )
                                    }),
                            )
                        }),
                )
            })
    }

    /// Unified macOS desktop theater view:
    /// - Top compact control bar (52px)
    /// - Left/center wide dark stage hosting embedded native AVPlayerView
    /// - Right fixed 340px episode/quality/info sidebar
    pub fn theater_view(&self, cx: &Context<Self>) -> impl IntoElement {
        let st = &self.online.detail;
        let cur_ep = st.active_ep.unwrap_or(1);
        let detail = st.detail.as_ref();
        let title = detail
            .map(|d| {
                if !d.meta.title.is_empty() {
                    d.meta.title.clone()
                } else {
                    d.episodes.title.clone()
                }
            })
            .unwrap_or_else(|| "正在播放".to_string());
        let episodes = detail
            .map(|d| d.episodes.episodes.clone())
            .unwrap_or_default();
        let intro = detail.map(|d| d.meta.intro.clone()).unwrap_or_default();
        let prev_ep = episodes.iter().find(|e| e.vid_index + 1 == cur_ep).cloned();
        let next_ep = episodes.iter().find(|e| e.vid_index == cur_ep + 1).cloned();
        let cur_ep_obj = episodes.iter().find(|e| e.vid_index == cur_ep).cloned();
        let title_prev = title.clone();
        let title_next = title.clone();
        let title_qual = title.clone();
        let panel_open = st.theater_panel_open;
        let theater_tab = st.theater_tab;
        let is_fav = st
            .series_id
            .as_deref()
            .is_some_and(|sid| self.db.is_drama_favorite(sid));
        let is_liked = st
            .active_vid
            .as_deref()
            .is_some_and(|vid| self.db.is_episode_liked(vid));
        let ep_comments_total = if st.ep_comments_total > 0 {
            st.ep_comments_total
        } else {
            st.ep_comments.len() as i64
        };

        let ctrl_vis = st.controls_visible;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x111115))
            .text_color(white())
            .text_sm()
            .when(ctrl_vis, |d| {
                d.child(
                    div()
                        .id("theater-top-bar")
                        .h(px(52.))
                        .flex_shrink_0()
                        .px_4()
                        .bg(rgb(0x191920))
                        .border_b_1()
                        .border_color(rgb(0x2a2a35))
                        .flex()
                        .items_center()
                        .justify_between()
                        .on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                            app.online.detail.controls_hovered = *hovered;
                            if *hovered {
                                app.online.detail.controls_visible = true;
                                if let Some(emb) = &app.embedded {
                                    emb.touch_activity();
                                }
                            }
                            cx.notify();
                        }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .id("theater-back")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(0x2a2a35))
                                    .hover(|s| s.bg(rgb(0x3a3a48)))
                                    .text_xs()
                                    .child("← 返回详情")
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.exit_theater();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{title}  ·  第 {cur_ep} 集")),
                            )
                            .when_some(st.playing_status.clone(), |d, msg| {
                                d.child(div().text_xs().text_color(rgb(0xa0a0b0)).child(msg))
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when_some(prev_ep, |d, ep| {
                                d.child(
                                    div()
                                        .id("theater-prev")
                                        .cursor_pointer()
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .bg(rgb(0x2a2a35))
                                        .hover(|s| s.bg(rgb(0x3a3a48)))
                                        .text_xs()
                                        .child("上一集")
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.play_online_episode(
                                                title_prev.clone(),
                                                ep.vid_index,
                                                ep.vid.clone(),
                                                Some(window.window_handle()),
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .when_some(next_ep, |d, ep| {
                                d.child(
                                    div()
                                        .id("theater-next")
                                        .cursor_pointer()
                                        .px_3()
                                        .py_1()
                                        .rounded_md()
                                        .bg(rgb(ACCENT))
                                        .hover(|s| s.bg(rgb(0xc93629)))
                                        .text_xs()
                                        .child("下一集 →")
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            app.play_online_episode(
                                                title_next.clone(),
                                                ep.vid_index,
                                                ep.vid.clone(),
                                                Some(window.window_handle()),
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id("theater-like")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .text_xs()
                                    .when(is_liked, |d| d.bg(rgb(0x4a2225)).text_color(rgb(0xff7a7a)))
                                    .when(!is_liked, |d| d.bg(rgb(0x2a2a35)).text_color(rgb(0xd0d0dc)))
                                    .child(if is_liked { "♥ 已赞" } else { "♡ 点赞" })
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.toggle_current_episode_like(cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id("theater-fav")
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .text_xs()
                                    .when(is_fav, |d| d.bg(rgb(0x4a351e)).text_color(rgb(0xffca6b)))
                                    .when(!is_fav, |d| d.bg(rgb(0x2a2a35)).text_color(rgb(0xd0d0dc)))
                                    .child(if is_fav { "★ 已收藏" } else { "☆ 收藏" })
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.toggle_current_series_favorite(cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id("theater-toggle-panel")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .bg(rgb(0x2a2a35))
                                    .hover(|s| s.bg(rgb(0x3a3a48)))
                                    .text_xs()
                                    .text_color(rgb(0xe0e0ec))
                                    .child(if panel_open {
                                        "收起选集 »"
                                    } else {
                                        "« 展开选集"
                                    })
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        app.online.detail.theater_panel_open =
                                            !app.online.detail.theater_panel_open;
                                        cx.notify();
                                    })),
                            ),
                    ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        // Left/center stage column: AVPlayerView area + unified 52px custom control bar
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .bg(rgb(0x0b0b0e))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(self.embedded.is_none(), |d| {
                                        d.child(
                                            div()
                                                .text_sm()
                                                .text_color(rgb(0xa0a0b0))
                                                .child(
                                                    st.playing_status
                                                        .clone()
                                                        .unwrap_or_else(|| "正在加载视频流…".into()),
                                                ),
                                        )
                                    }),
                            )
                            .when(ctrl_vis, |d| {
                                d.child(self.player_control_bar(false, cx))
                            }),
                    )
                    .when(panel_open, |d| {
                        d.child(
                            // Right desktop episode & quality panel (340px, collapsible)
                            div()
                                .w(px(340.))
                                .flex_shrink_0()
                                .h_full()
                                .bg(rgb(0x18181f))
                                .border_l_1()
                                .border_color(rgb(0x2a2a35))
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_4()
                                    .pb_2()
                                    .border_b_1()
                                    .border_color(rgb(0x2a2a35))
                                    .child(
                                        div()
                                            .id("ttab-eps")
                                            .cursor_pointer()
                                            .text_xs()
                                            .when(theater_tab == 0, |d| {
                                                d.text_color(white())
                                                    .font_weight(FontWeight::BOLD)
                                            })
                                            .when(theater_tab != 0, |d| d.text_color(rgb(0x8c8c9c)))
                                            .child(format!("选集（{}）", episodes.len()))
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.online.detail.theater_tab = 0;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("ttab-comments")
                                            .cursor_pointer()
                                            .text_xs()
                                            .when(theater_tab == 1, |d| {
                                                d.text_color(white())
                                                    .font_weight(FontWeight::BOLD)
                                            })
                                            .when(theater_tab != 1, |d| d.text_color(rgb(0x8c8c9c)))
                                            .child(format!("评论区（{ep_comments_total}）"))
                                            .on_click(cx.listener(|app, _, _, cx| {
                                                app.online.detail.theater_tab = 1;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .when(theater_tab == 0, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(0x9a9aaa))
                                                .child("清晰度切换"),
                                        )
                                        .child(div().flex().flex_wrap().gap_1().children(
                                            QUALITIES.iter().enumerate().map(|(i, (val, label))| {
                                                let selected = st.quality == *val;
                                                let v = *val;
                                                let ep_opt = cur_ep_obj.clone();
                                                let t = title_qual.clone();
                                                div()
                                                    .id(("tqual", i))
                                                    .cursor_pointer()
                                                    .rounded_md()
                                                    .px_2()
                                                    .py_1()
                                                    .text_xs()
                                                    .when(selected, |d| d.bg(rgb(ACCENT)).text_color(white()))
                                                    .when(!selected, |d| {
                                                        d.bg(rgb(0x262630))
                                                            .text_color(rgb(0xd0d0dc))
                                                            .hover(|s| s.bg(rgb(0x343442)))
                                                    })
                                                    .child(*label)
                                                    .on_click(cx.listener(move |app, _, window, cx| {
                                                        app.online.detail.quality = v;
                                                        if let Some(ep) = &ep_opt {
                                                            app.play_online_episode(
                                                                t.clone(),
                                                                ep.vid_index,
                                                                ep.vid.clone(),
                                                                Some(window.window_handle()),
                                                                cx,
                                                            );
                                                        } else {
                                                            cx.notify();
                                                        }
                                                    }))
                                            }),
                                        )),
                                )
                                .child(
                                    div()
                                        .id(("theater-eps", st.generation))
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .children(episodes.chunks(5).map(|row| {
                                                    div()
                                                        .flex()
                                                        .gap_2()
                                                        .children(row.iter().map(|ep| {
                                                            let idx = ep.vid_index;
                                                            let vid = ep.vid.clone();
                                                            let t = title.clone();
                                                            let active = st.active_ep == Some(idx);
                                                            div()
                                                                .id(("tep", idx as usize))
                                                                .flex_1()
                                                                .h(px(34.))
                                                                .rounded_md()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .when(active, |d| {
                                                                    d.bg(rgb(ACCENT))
                                                                        .text_color(white())
                                                                        .font_weight(FontWeight::SEMIBOLD)
                                                                })
                                                                .when(!active, |d| {
                                                                    d.bg(rgb(0x262630))
                                                                        .text_color(rgb(0xd8d8e4))
                                                                        .hover(|s| s.bg(rgb(0x363646)))
                                                                })
                                                                .child(format!("{idx}"))
                                                                .on_click(cx.listener(
                                                                    move |app, _, window, cx| {
                                                                        app.play_online_episode(
                                                                            t.clone(),
                                                                            idx,
                                                                            vid.clone(),
                                                                            Some(window.window_handle()),
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                        }))
                                                        .children((row.len()..5).map(|_| div().flex_1()))
                                                })),
                                        ),
                                )
                                .when(!intro.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .pt_2()
                                            .max_h(px(74.))
                                            .overflow_hidden()
                                            .border_t_1()
                                            .border_color(rgb(0x2a2a35))
                                            .text_xs()
                                            .text_color(rgb(0x8c8c9c))
                                            .child(intro),
                                    )
                                })
                            })
                            .when(theater_tab == 1, |d| {
                                d.child(
                                    div()
                                        .id(("theater-comments", st.play_generation))
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .when(st.ep_comments_loading && st.ep_comments.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .py_6()
                                                    .text_center()
                                                    .text_xs()
                                                    .text_color(rgb(0x8c8c9c))
                                                    .child("正在加载本集评论…"),
                                            )
                                        })
                                        .when(!st.ep_comments_loading && st.ep_comments.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .py_6()
                                                    .text_center()
                                                    .text_xs()
                                                    .text_color(rgb(0x8c8c9c))
                                                    .child("本集暂无评论"),
                                            )
                                        })
                                        .children(st.ep_comments.iter().enumerate().map(|(i, c)| {
                                            let cid = c.comment_id.clone();
                                            let liked = st.liked_comments.contains(&cid);
                                            let likes = c.digg_count + i64::from(liked);
                                            div()
                                                .p_2()
                                                .rounded_md()
                                                .bg(rgb(0x20202a))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(rgb(0xc8c8d8))
                                                                .child(if c.user_name.is_empty() {
                                                                    "红果剧友".to_string()
                                                                } else {
                                                                    c.user_name.clone()
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(("tc-like", i))
                                                                .cursor_pointer()
                                                                .text_xs()
                                                                .text_color(rgb(if liked {
                                                                    0xff7a7a
                                                                } else {
                                                                    0x8c8c9c
                                                                }))
                                                                .child(format!(
                                                                    "{} {likes}",
                                                                    if liked { "♥" } else { "♡" }
                                                                ))
                                                                .on_click(cx.listener(
                                                                    move |app, _, _, cx| {
                                                                        if !app
                                                                            .online
                                                                            .detail
                                                                            .liked_comments
                                                                            .remove(&cid)
                                                                        {
                                                                            app.online
                                                                                .detail
                                                                                .liked_comments
                                                                                .insert(cid.clone());
                                                                        }
                                                                        cx.notify();
                                                                    },
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(0xe2e2ee))
                                                        .child(c.text.clone()),
                                                )
                                        }))
                                        .when(st.ep_comments_has_more && !st.ep_comments_loading, |d| {
                                            d.child(
                                                div()
                                                    .id("tc-more")
                                                    .cursor_pointer()
                                                    .py_2()
                                                    .text_center()
                                                    .text_xs()
                                                    .text_color(rgb(ACCENT))
                                                    .child("加载更多评论")
                                                    .on_click(cx.listener(|app, _, _, cx| {
                                                        app.load_episode_comments(false, cx);
                                                    })),
                                            )
                                        }),
                                )
                            }),
                        )
                    }),
            )
    }
}
