mod catalog;
mod decrypt;
mod discover;
use discover::{ONLINE_BROWSE, ONLINE_DISCOVER, OnlineState};
mod icons;
mod library;
mod native;
mod stream_proxy;
use gpui::{prelude::*, *};
use library::{Film, Library};
use native::Player;
use objc2::rc::Retained;
use objc2_app_kit::NSSearchField;
use objc2_foundation::NSString;
use std::{path::PathBuf, sync::Arc, time::Duration};

pub const ACCENT: u32 = 0xe34534;

#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: u32,
    pub sidebar_bg: u32,
    pub card_bg: u32,
    pub card_hover: u32,
    pub elevated: u32,
    pub border: u32,
    pub accent: u32,
    pub accent_soft: u32,
    pub accent_text: u32,
    pub gold: u32,
    pub badge_gold_bg: u32,
    pub ink: u32,
    pub sub: u32,
    pub muted: u32,
    pub text_body: u32,
    pub active_nav_bg: u32,
    pub active_nav_text: u32,
    pub stage_bg: u32,
}

impl Theme {
    pub const fn dark() -> Self {
        Self {
            bg: 0x0d0d11,
            sidebar_bg: 0x121217,
            card_bg: 0x16161d,
            card_hover: 0x1e1e27,
            elevated: 0x22222d,
            border: 0x252530,
            accent: 0xe34534,
            accent_soft: 0x381d1b,
            accent_text: 0xff7a5c,
            gold: 0xe5a94c,
            badge_gold_bg: 0x2d2418,
            ink: 0xf2f2f7,
            sub: 0x9090a3,
            muted: 0x626274,
            text_body: 0xc8c8d8,
            active_nav_bg: 0x22222d,
            active_nav_text: 0xffffff,
            stage_bg: 0x08080b,
        }
    }

    pub const fn light() -> Self {
        Self {
            bg: 0xffffff,
            sidebar_bg: 0xfafafb,
            card_bg: 0xffffff,
            card_hover: 0xf5f5f7,
            elevated: 0xf2f2f5,
            border: 0xeaeaee,
            accent: 0xff2e55,
            accent_soft: 0xfff0f3,
            accent_text: 0xff2e55,
            gold: 0xd48806,
            badge_gold_bg: 0xfff7e6,
            ink: 0x18181c,
            sub: 0x6b6b76,
            muted: 0x9a9aa6,
            text_body: 0x4a4a55,
            active_nav_bg: 0xfff0f3,
            active_nav_text: 0xff2e55,
            stage_bg: 0x0b0b0e,
        }
    }
}

const SECTIONS: [&str; 3] = ["本地片库", "本机收藏", "播放历史"];
actions!(
    hongguo,
    [
        Quit,
        Import,
        Find,
        GoBack,
        Reload,
        PrevItem,
        NextItem,
        TogglePlay,
        SeekBack,
        SeekForward,
        ToggleFullscreen,
        ToggleMute,
        ToggleClean,
        VolumeUp,
        VolumeDown,
        Copy,
        Paste,
        Cut,
        SelectAll
    ]
);

fn clock(seconds: f64) -> String {
    let s = seconds as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

struct Home {
    main_window: AnyWindowHandle,
    online: OnlineState,
    embedded: Option<native::EmbeddedPlayer>,
    db: Library,
    films: Vec<Film>,
    player: Option<Player>,
    search: Retained<NSSearchField>,
    submit: Retained<native::SearchSubmit>,
    query: String,
    tab: usize,
    sidebar_collapsed: bool,
    pub dark_mode: bool,
    pub video_fullscreen: bool,
    notice: String,
    art: Arc<Image>,
    removing: Option<i64>,
}

impl Home {
    fn new(window: &Window, db: Library, cx: &mut Context<Self>) -> Self {
        let films = db.list().expect("读取本地片库失败");
        cx.spawn(async move |this, cx| {
            let mut ticks = 0;
            loop {
                Timer::after(Duration::from_millis(33)).await;
                ticks += 1;
                if this
                    .update(cx, |app, cx| {
                        if let Some(emb) = &mut app.embedded {
                            emb.tick_hud();
                            match emb.poll_gesture() {
                                native::PlayerGesture::SingleClick => {
                                    emb.toggle_play_pause();
                                    let (playing, cur, dur) = emb.playback_state();
                                    app.online.detail.is_playing = playing;
                                    if !app.online.detail.seeking {
                                        app.online.detail.current_sec = cur;
                                    }
                                    app.online.detail.duration_sec = dur;
                                    emb.show_hud(
                                        if playing { "▶ 播放" } else { "⏸ 已暂停" },
                                        false,
                                    );
                                    cx.notify();
                                }
                                native::PlayerGesture::DoubleClick => {
                                    app.video_fullscreen = !app.video_fullscreen;
                                    emb.set_fullscreen(app.video_fullscreen);
                                    cx.notify();
                                }
                                native::PlayerGesture::LongPressStart => {
                                    emb.set_temp_speed(true);
                                    emb.show_hud("»» 正在 2.0× 倍速播放", true);
                                }
                                native::PlayerGesture::LongPressEnd => {
                                    emb.set_temp_speed(false);
                                    emb.clear_hud();
                                }
                                native::PlayerGesture::None => {}
                            }
                            let dir = emb.poll_scroll();
                            if dir != 0 {
                                if app.online.detail.theater {
                                    // Cinema mode: scroll adjusts volume (never accidentally skips episodes)
                                    let delta = if dir < 0 { 0.05 } else { -0.05 };
                                    let vol = emb.adjust_volume(delta);
                                    app.online.detail.muted = vol <= 0.001;
                                    emb.show_hud(
                                        &format!("音量 {}%", (vol * 100.0).round() as u32),
                                        false,
                                    );
                                    cx.notify();
                                } else if app.tab == ONLINE_DISCOVER
                                    && app.online.detail.series_id.is_none()
                                {
                                    // Feed mode: scroll switches stories
                                    app.step_discover_story(dir, cx);
                                }
                            }
                        }
                        if ticks % 3 == 0 {
                            app.tick_danmaku();
                        }
                        if ticks % 8 != 0 {
                            return;
                        }
                        if let Some(emb) = &mut app.embedded {
                            if app.video_fullscreen {
                                let bot = if app.online.detail.controls_visible {
                                    52.0
                                } else {
                                    0.0
                                };
                                emb.sync_layout(0.0, 0.0, 0.0, bot);
                            }
                            let keep_controls = app.online.detail.seeking
                                || app.online.detail.progress_hovered
                                || app.online.detail.controls_hovered
                                || app.online.discover.drawer.is_some();
                            let buffering = emb.is_buffering();
                            let (playing, cur, dur) = emb.playback_state();
                            let want_controls =
                                keep_controls || !playing || emb.is_mouse_recently_active();
                            emb.update_overlay_visibility(
                                keep_controls,
                                app.online.discover.clean_screen,
                            );
                            let cur_changed = !app.online.detail.seeking
                                && (cur - app.online.detail.current_sec).abs() >= 0.25;
                            if want_controls != app.online.detail.controls_visible
                                || playing != app.online.detail.is_playing
                                || buffering != app.online.detail.buffering
                                || cur_changed
                                || (dur - app.online.detail.duration_sec).abs() >= 0.25
                            {
                                app.online.detail.controls_visible = want_controls;
                                app.online.detail.is_playing = playing;
                                app.online.detail.buffering = buffering;
                                if !app.online.detail.seeking {
                                    app.online.detail.current_sec = cur;
                                }
                                app.online.detail.duration_sec = dur;
                                cx.notify();
                            }
                            if emb.poll_ended() {
                                if app.online.detail.theater {
                                    app.play_next_online_episode(cx);
                                } else if app.tab == ONLINE_DISCOVER
                                    && app.online.detail.series_id.is_none()
                                    && app.online.detail.auto_next
                                {
                                    app.play_next_discover_episode(cx);
                                }
                            }
                        }
                        let q = app.search.stringValue().to_string().trim().to_lowercase();
                        if q != app.query {
                            app.query = q;
                            app.removing = None;
                            cx.notify();
                        }
                        if app.submit.take() && app.is_online_tab() && !app.query.is_empty() {
                            let kw = app.search.stringValue().to_string();
                            app.run_search(kw, true, cx);
                        }
                        if let Some(player) = &app.player {
                            let closed = player.closed();
                            if closed || ticks % 4 == 0 {
                                app.checkpoint();
                                if closed {
                                    app.player = None;
                                }
                                cx.notify();
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.on_app_quit(|this, _| {
            this.checkpoint();
            this.player = None;
            this.embedded = None;
            async {}
        })
        .detach();
        let search = native::search_field(window);
        let mut home = Self {
            main_window: window.window_handle(),
            online: OnlineState::default(),
            embedded: None,
            db,
            films,
            player: None,
            submit: native::SearchSubmit::attach(&search),
            search,
            query: String::new(),
            tab: ONLINE_BROWSE,
            sidebar_collapsed: false,
            dark_mode: true,
            video_fullscreen: false,
            notice: String::new(),
            removing: None,
            art: Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                include_bytes!("../assets/coast.svg").to_vec(),
            )),
        };
        home.switch(ONLINE_BROWSE);
        home.reload_drama_favorites(cx);
        home.reload_drama_history(cx);
        home.load_browse(true, cx);
        home
    }

    fn reload(&mut self) {
        match self.db.list() {
            Ok(films) => self.films = films,
            Err(e) => self.notice = format!("读取片库失败：{e}"),
        }
    }

    fn checkpoint(&mut self) {
        let Some(player) = &mut self.player else {
            return;
        };
        match player.progress() {
            Ok(Some((t, duration))) => {
                if let Some(film) = self.films.iter_mut().find(|f| f.id == player.id) {
                    if (film.position - t).abs() < 0.05 && film.watched != 0 {
                        return;
                    }
                    if let Err(e) = self.db.save(film.id, t, duration) {
                        self.notice = format!("保存进度失败：{e}");
                    } else {
                        film.position = t;
                        film.duration = duration;
                        film.watched = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs() as i64;
                    }
                }
            }
            Err(message) => {
                self.notice = message.into();
                self.player = None;
            }
            Ok(None) => {}
        }
    }

    fn play(&mut self, id: i64) {
        if let Some(p) = &self.player
            && p.id == id
            && !p.closed()
        {
            p.show();
            return;
        }
        self.checkpoint();
        self.player = None;
        self.notice.clear();
        self.removing = None;
        let Some(movie) = self.films.iter().find(|m| m.id == id) else {
            return;
        };
        match Player::open(id, &movie.title, &movie.path, movie.resume(), None) {
            Ok(p) => self.player = Some(p),
            Err(e) => self.notice = e.into(),
        }
    }

    pub fn theme(&self) -> Theme {
        if self.dark_mode {
            Theme::dark()
        } else {
            Theme::light()
        }
    }

    pub fn sidebar_width(&self) -> f64 {
        if self.sidebar_collapsed { 68.0 } else { 200.0 }
    }

    fn switch(&mut self, tab: usize) {
        if self.video_fullscreen {
            if let Some(emb) = &self.embedded {
                emb.set_fullscreen(false);
            }
            self.video_fullscreen = false;
        }
        self.embedded = None;
        self.online.detail.theater = false;
        self.tab = tab;
        let hide_search = tab == ONLINE_DISCOVER;
        self.search.setHidden(hide_search);
        self.search
            .setPlaceholderString(Some(&NSString::from_str(if self.is_online_tab() {
                "搜索短剧或演员（回车全站搜）"
            } else {
                "搜索本地片库"
            })));
        self.search.setStringValue(&NSString::from_str(""));
        self.query.clear();
        self.notice.clear();
        self.removing = None;
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("添加到片库".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let videos = cx
                .background_executor()
                .spawn(async move { library::collect(paths) })
                .await;
            let _ = this.update(cx, |home, cx| {
                home.switch(0);
                home.notice = match home.db.add(&videos) {
                    Ok(_) if videos.is_empty() => {
                        "未找到 MP4、MOV 或 M4V 文件。请选择视频所在的文件夹。".into()
                    }
                    Ok(0) => "所选影片已在片库中。".into(),
                    Ok(n) => format!("已添加 {n} 部影片，原文件保留在原位置。"),
                    Err(e) => format!("导入失败：{e}"),
                };
                home.reload();
                cx.notify();
            });
        })
        .detach();
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let collapsed = self.sidebar_collapsed;
        let dark = self.dark_mode;
        let counts = [
            self.films.len(),
            self.films.iter().filter(|f| f.favorite).count(),
            self.films.iter().filter(|f| f.watched > 0).count(),
        ];
        div()
            .flex()
            .flex_col()
            .w(px(self.sidebar_width() as f32))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(t.sidebar_bg))
            .border_r_1()
            .border_color(rgb(t.border))
            .px(px(if collapsed { 10. } else { 14. }))
            .py_4()
            .child(
                div()
                    .h(px(52.))
                    .flex()
                    .items_center()
                    .when(collapsed, |d| d.justify_center())
                    .gap_3()
                    .px(px(if collapsed { 0. } else { 6. }))
                    .child(
                        div()
                            .size(px(34.))
                            .rounded(px(10.))
                            .bg(rgb(t.accent))
                            .flex()
                            .justify_center()
                            .items_center()
                            .flex_shrink_0()
                            .text_color(white())
                            .child("▶"),
                    )
                    .when(!collapsed, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::BOLD)
                                                .text_lg()
                                                .text_color(rgb(t.ink))
                                                .child("红果"),
                                        )
                                        .child(
                                            div()
                                                .rounded_full()
                                                .px_2()
                                                .py(px(1.))
                                                .bg(rgb(t.elevated))
                                                .text_xs()
                                                .text_color(rgb(t.muted))
                                                .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(t.muted))
                                        .child("桌面客户端"),
                                ),
                        )
                    }),
            )
            .child(self.online_nav(cx))
            .when(!collapsed, |d| {
                d.child(
                    div()
                        .mt_4()
                        .mb_2()
                        .px_3()
                        .text_xs()
                        .text_color(rgb(t.muted))
                        .child("本机视频"),
                )
            })
            .when(collapsed, |d| {
                d.child(div().my_3().h(px(1.)).bg(rgb(t.border)))
            })
            .children(SECTIONS.iter().enumerate().map(|(i, name)| {
                let active = self.tab == i;
                div()
                    .id(("tab", i))
                    .mb_1()
                    .h(px(38.))
                    .px(px(if collapsed { 0. } else { 12. }))
                    .rounded_lg()
                    .flex()
                    .items_center()
                    .when(collapsed, |d| d.justify_center())
                    .gap_3()
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(rgb(t.active_nav_bg))
                            .text_color(rgb(t.active_nav_text))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |d| {
                        d.text_color(rgb(t.sub))
                            .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                    })
                    .child(div().text_base().w_4().text_center().child(["▦", "♡", "◷"][i]))
                    .when(!collapsed, |d| {
                        d.child(div().flex_1().child(*name))
                            .child(div().text_xs().text_color(rgb(t.muted)).child(counts[i].to_string()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.switch(i);
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(t.border))
                    .pt_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("toggle-theme")
                            .h(px(36.))
                            .px(px(if collapsed { 0. } else { 10. }))
                            .rounded_lg()
                            .flex()
                            .items_center()
                            .when(collapsed, |d| d.justify_center())
                            .when(!collapsed, |d| d.justify_between())
                            .gap_2()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(t.sub))
                            .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(if dark { "☾" } else { "☀" })
                                    .when(!collapsed, |d| d.child("深色模式")),
                            )
                            .when(!collapsed, |d| {
                                d.child(
                                    div()
                                        .w(px(30.))
                                        .h(px(16.))
                                        .rounded_full()
                                        .p(px(2.))
                                        .bg(rgb(if dark { t.accent } else { t.border }))
                                        .flex()
                                        .items_center()
                                        .when(dark, |d| d.justify_end())
                                        .child(div().size(px(12.)).rounded_full().bg(white())),
                                )
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dark_mode = !this.dark_mode;
                                native::set_window_appearance(window, this.dark_mode);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("toggle-sidebar")
                            .h(px(34.))
                            .px(px(if collapsed { 0. } else { 10. }))
                            .rounded_lg()
                            .flex()
                            .items_center()
                            .when(collapsed, |d| d.justify_center())
                            .gap_2()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(rgb(t.sub))
                            .hover(|s| s.bg(rgb(t.card_hover)).text_color(rgb(t.ink)))
                            .child(if collapsed { "»" } else { "«" })
                            .when(!collapsed, |d| d.child("收起侧栏"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_collapsed = !this.sidebar_collapsed;
                                cx.notify();
                            })),
                    ),
            )
    }

    fn hero(&self, cx: &Context<Self>) -> impl IntoElement {
        let recent = self
            .films
            .iter()
            .filter(|f| f.resume() > 0.)
            .max_by_key(|f| f.watched);
        let focus = recent.or_else(|| self.films.first());
        let id = focus.map(|f| f.id);
        let subtitle = match focus {
            Some(f) if f.resume() > 0. => {
                format!("已播放 {}   /   {}", clock(f.position), clock(f.duration))
            }
            Some(f) if is_sample(f) => "20 秒静音测试片  ·  色条与时间码".into(),
            Some(f) => format!("本地视频  ·  {}", format_of(f)),
            None => "选择本地视频或文件夹开始播放".into(),
        };
        div()
            .w_full()
            .h(px(222.))
            .flex_shrink_0()
            .relative()
            .rounded(px(18.))
            .overflow_hidden()
            .bg(rgb(0x282539))
            .child(
                img(self.art.clone())
                    .size_full()
                    .absolute()
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .px_8()
                    .gap_2()
                    .text_color(white())
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0xffccac))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if recent.is_some() {
                                "继 续 观 看"
                            } else {
                                "本 地 放 映"
                            }),
                    )
                    .child(
                        div()
                            .w(relative(0.65))
                            .truncate()
                            .text_3xl()
                            .font_weight(FontWeight::BOLD)
                            .child(
                                focus
                                    .map(|f| f.title.clone())
                                    .unwrap_or_else(|| "我的私人片库".into()),
                            ),
                    )
                    .child(div().text_sm().text_color(rgb(0xddd8e5)).child(subtitle))
                    .child(
                        div()
                            .id("hero")
                            .mt_3()
                            .rounded_full()
                            .bg(white())
                            .text_color(rgb(0x141419))
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .w(px(120.))
                            .h(px(38.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(0xffe9de)))
                            .child(if id.is_none() {
                                "＋  导入视频"
                            } else if recent.is_some() {
                                "▶   继续播放"
                            } else {
                                "▶   立即播放"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(id) = id {
                                    this.play(id)
                                } else {
                                    this.import(cx)
                                }
                                cx.notify();
                            })),
                    ),
            )
    }

    fn row(&self, film: &Film, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let id = film.id;
        let selected = self.player.as_ref().is_some_and(|p| p.id == id);
        let sub = if film.watched > 0 {
            if film.position + 2. >= film.duration {
                "已看完".into()
            } else {
                format!("{}  /  {}", clock(film.position), clock(film.duration))
            }
        } else if is_sample(film) {
            "00:20".into()
        } else {
            "未播放".into()
        };
        let action =
            move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.play(id);
                cx.notify();
            };
        div()
            .id(("item", id as usize))
            .flex()
            .items_center()
            .gap_4()
            .flex_shrink_0()
            .h(px(80.))
            .border_b_1()
            .border_color(rgb(t.border))
            .child(
                div()
                    .id("start")
                    .cursor_pointer()
                    .w(px(86.))
                    .h(px(50.))
                    .rounded_lg()
                    .overflow_hidden()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .bg(rgb(t.stage_bg))
                    .child(
                        img(self.art.clone())
                            .absolute()
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                    .child(div().text_color(white()).child("▶"))
                    .on_click(cx.listener(action)),
            )
            .child(
                div()
                    .id("title")
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if selected { t.accent } else { t.ink }))
                            .child(film.title.clone()),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_xs()
                            .text_color(rgb(t.sub))
                            .child(format!("{}    ·    {sub}", format_of(film))),
                    )
                    .on_click(cx.listener(action)),
            )
            .child(
                div()
                    .id("favorite")
                    .cursor_pointer()
                    .px_2()
                    .text_xl()
                    .text_color(rgb(if film.favorite { t.accent } else { t.sub }))
                    .hover(|s| s.text_color(rgb(t.accent)))
                    .child(if film.favorite { "♥" } else { "♡" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(e) = this.db.favorite(id) {
                            this.notice = e.to_string();
                        }
                        this.reload();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("remove")
                    .cursor_pointer()
                    .text_xs()
                    .text_color(rgb(t.sub))
                    .hover(|s| s.text_color(rgb(t.accent)))
                    .child(if self.removing == Some(id) {
                        "确认移除"
                    } else {
                        "移除"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.removing == Some(id) {
                            if this.player.as_ref().is_some_and(|p| p.id == id) {
                                this.player = None;
                            }
                            if let Err(e) = this.db.remove(id) {
                                this.notice = e.to_string();
                            } else {
                                this.notice = "已从片库移除，原文件未删除。".into();
                            }
                            this.reload();
                            this.removing = None;
                        } else {
                            this.removing = Some(id);
                            this.notice = "再次点击确认，仅移除片库记录和观看进度。".into();
                        }
                        cx.notify();
                    })),
            )
    }
}

fn format_of(f: &Film) -> String {
    f.path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_uppercase()
}
fn is_sample(f: &Film) -> bool {
    f.path.file_name().is_some_and(|n| n == "PlaybackTest.mp4")
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        if self.is_online_tab() {
            let ctrl_vis = self.online.detail.controls_visible;
            if self.video_fullscreen && self.embedded.is_some() {
                if let Some(emb) = &mut self.embedded {
                    emb.sync_layout(0.0, 0.0, 0.0, if ctrl_vis { 52.0 } else { 0.0 });
                }
                return self.fullscreen_player_view(cx).into_any_element();
            }
            if self.online.detail.theater {
                let right_w = if self.online.detail.theater_panel_open {
                    340.0
                } else {
                    0.0
                };
                let bar_h = if ctrl_vis { 52.0 } else { 0.0 };
                if let Some(emb) = &mut self.embedded {
                    emb.sync_layout(0.0, bar_h, right_w, bar_h);
                }
                return self.theater_view(cx).into_any_element();
            }
            let left_w = self.sidebar_width();
            let right_w = if self.online.discover.drawer.is_some() {
                404.0
            } else {
                84.0
            };
            if self.tab == ONLINE_DISCOVER && self.online.detail.series_id.is_none()
                && let Some(emb) = &mut self.embedded
            {
                let bot_h = if ctrl_vis { 52.0 } else { 0.0 };
                emb.sync_layout(left_w, 56.0, right_w, bot_h);
            }
            return div()
                .size_full()
                .flex()
                .bg(rgb(t.bg))
                .text_color(rgb(t.ink))
                .text_sm()
                .child(self.sidebar(cx))
                .child(self.online_view(window, cx))
                .into_any_element();
        }
        let mut films: Vec<_> = self
            .films
            .iter()
            .filter(|f| {
                let show = match self.tab {
                    1 => f.favorite,
                    2 => f.watched > 0,
                    _ => true,
                };
                show && f.title.to_lowercase().contains(&self.query)
            })
            .collect();
        if self.tab == 2 {
            films.sort_by_key(|f| std::cmp::Reverse(f.watched));
        }
        let empty = if !self.query.is_empty() {
            "没有匹配的影片"
        } else {
            [
                "片库为空，点击右上角导入视频",
                "点击影片旁的心形按钮即可收藏",
                "播放后的影片会出现在这里",
            ][self.tab]
        };
        div()
            .size_full()
            .flex()
            .bg(rgb(t.bg))
            .text_color(rgb(t.ink))
            .text_sm()
            .child(self.sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .px(px(30.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(px(84.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child(SECTIONS[self.tab]),
                            )
                            .child(
                                div()
                                    .id("import")
                                    .px_4()
                                    .py_2()
                                    .bg(rgb(ACCENT))
                                    .text_color(white())
                                    .rounded_lg()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(0xc93629)))
                                    .child("＋  导入视频")
                                    .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
                            ),
                    )
                    .when(self.tab == 0 && self.query.is_empty(), |d| {
                        d.child(self.hero(cx))
                    })
                    .child(
                        div()
                            .h(px(64.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_base().child(
                                format!(
                                    "{}  ·  {}",
                                    if self.query.is_empty() {
                                        "影片"
                                    } else {
                                        "搜索结果"
                                    },
                                    films.len()
                                ),
                            ))
                            .child(div().text_xs().text_color(rgb(t.sub)).child(
                                if self.notice.is_empty() {
                                    "支持 MP4、MOV、M4V".into()
                                } else {
                                    self.notice.clone()
                                },
                            )),
                    )
                    .child(
                        div()
                            .id(("list", self.tab))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .when(films.is_empty(), |d| {
                                d.child(
                                    div().py_8().text_center().text_color(rgb(t.sub)).child(empty),
                                )
                            })
                            .children(films.into_iter().map(|f| self.row(f, cx))),
                    ),
            )
            .into_any_element()
    }
}

fn library() -> Result<Library, Box<dyn std::error::Error>> {
    let home = std::env::var_os("HOME").ok_or("缺少用户目录")?;
    let root = PathBuf::from(home).join("Library/Application Support/HongguoNative");
    std::fs::create_dir_all(&root)?;
    let file = root.join("Library.sqlite3");
    let first = !file.exists();
    let mut db = Library::open(&file)?;
    if first {
        let demo = root.join("PlaybackTest.mp4");
        if !demo.exists() {
            std::fs::write(&demo, include_bytes!("../assets/PlaybackTest.mp4"))?;
        }
        db.add(&[demo])?;
    }
    let args = std::env::args_os().skip(1).map(PathBuf::from).collect();
    db.add(&library::collect(args))?;
    Ok(db)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    catalog::start_cold_warmup();
    let db = library()?;
    Application::new()
        .with_assets(icons::EmbeddedAssets)
        .run(move |cx| {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-o", Import, None),
            KeyBinding::new("cmd-[", GoBack, None),
            KeyBinding::new("escape", GoBack, None),
            KeyBinding::new("up", PrevItem, None),
            KeyBinding::new("down", NextItem, None),
            KeyBinding::new("space", TogglePlay, None),
            KeyBinding::new("left", SeekBack, None),
            KeyBinding::new("right", SeekForward, None),
            KeyBinding::new("f", ToggleFullscreen, None),
            KeyBinding::new("m", ToggleMute, None),
            KeyBinding::new("c", ToggleClean, None),
            KeyBinding::new("=", VolumeUp, None),
            KeyBinding::new("-", VolumeDown, None),
            KeyBinding::new("cmd-r", Reload, None),
            KeyBinding::new("cmd-f", Find, None),
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("cmd-v", Paste, None),
            KeyBinding::new("cmd-x", Cut, None),
            KeyBinding::new("cmd-a", SelectAll, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.set_menus(vec![
            Menu {
                name: "红果".into(),
                items: vec![MenuItem::action("退出红果", Quit)],
            },
            Menu {
                name: "文件".into(),
                items: vec![
                    MenuItem::action("导入视频或文件夹…", Import),
                    MenuItem::action("搜索片库", Find),
                    MenuItem::action("返回列表", GoBack),
                    MenuItem::action("刷新片库", Reload),
                ],
            },
            Menu {
                name: "编辑".into(),
                items: vec![
                    MenuItem::os_action("剪切", Cut, OsAction::Cut),
                    MenuItem::os_action("复制", Copy, OsAction::Copy),
                    MenuItem::os_action("粘贴", Paste, OsAction::Paste),
                    MenuItem::os_action("全选", SelectAll, OsAction::SelectAll),
                ],
            },
        ]);
        let bounds = Bounds::centered(None, size(px(1200.), px(780.)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(920.), px(620.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("红果 · 短剧".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |w, cx| cx.new(|cx| Home::new(w, db, cx)),
            )
            .expect("无法创建主窗口");
        let home = window.update(cx, |_, _, cx| cx.entity()).unwrap();
        let back = home.clone();
        cx.on_action(move |_: &GoBack, cx| {
            back.update(cx, |app, cx| {
                if app.video_fullscreen {
                    app.video_fullscreen = false;
                    if let Some(emb) = &app.embedded {
                        emb.set_fullscreen(false);
                    }
                    cx.notify();
                } else if app.online.detail.theater {
                    app.exit_theater();
                    cx.notify();
                } else if app.online.detail.series_id.is_some() {
                    app.close_series();
                    cx.notify();
                } else if app.tab == ONLINE_DISCOVER && app.online.discover.drawer.is_some() {
                    app.online.discover.drawer = None;
                    cx.notify();
                }
            })
        });
        let prev_h = home.clone();
        cx.on_action(move |_: &PrevItem, cx| {
            prev_h.update(cx, |app, cx| {
                if app.online.detail.theater {
                    if let Some(emb) = &mut app.embedded {
                        let vol = emb.adjust_volume(0.05);
                        app.online.detail.muted = vol <= 0.001;
                        emb.show_hud(&format!("音量 {}%", (vol * 100.0).round() as u32), false);
                        cx.notify();
                    }
                } else if app.tab == ONLINE_DISCOVER && app.online.detail.series_id.is_none() {
                    app.step_discover_story(-1, cx);
                }
            })
        });
        let next_h = home.clone();
        cx.on_action(move |_: &NextItem, cx| {
            next_h.update(cx, |app, cx| {
                if app.online.detail.theater {
                    if let Some(emb) = &mut app.embedded {
                        let vol = emb.adjust_volume(-0.05);
                        app.online.detail.muted = vol <= 0.001;
                        emb.show_hud(&format!("音量 {}%", (vol * 100.0).round() as u32), false);
                        cx.notify();
                    }
                } else if app.tab == ONLINE_DISCOVER && app.online.detail.series_id.is_none() {
                    app.step_discover_story(1, cx);
                }
            })
        });
        let clean_h = home.clone();
        cx.on_action(move |_: &ToggleClean, cx| {
            clean_h.update(cx, |app, cx| {
                if app.online.detail.theater {
                    app.online.detail.theater_panel_open = !app.online.detail.theater_panel_open;
                    cx.notify();
                } else if app.tab == ONLINE_DISCOVER && app.online.detail.series_id.is_none() {
                    app.online.discover.clean_screen = !app.online.discover.clean_screen;
                    if let Some(emb) = &mut app.embedded {
                        if app.online.discover.clean_screen {
                            emb.clear_danmaku();
                        }
                        emb.update_overlay_visibility(false, app.online.discover.clean_screen);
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
                }
            })
        });
        let play_h = home.clone();
        cx.on_action(move |_: &TogglePlay, cx| {
            play_h.update(cx, |app, cx| {
                if let Some(emb) = &mut app.embedded {
                    emb.touch_activity();
                    emb.toggle_play_pause();
                    let (playing, cur, dur) = emb.playback_state();
                    app.online.detail.controls_visible = true;
                    app.online.detail.is_playing = playing;
                    app.online.detail.current_sec = cur;
                    app.online.detail.duration_sec = dur;
                    emb.show_hud(if playing { "▶ 播放" } else { "⏸ 已暂停" }, false);
                    cx.notify();
                }
            })
        });
        let sb_h = home.clone();
        cx.on_action(move |_: &SeekBack, cx| {
            sb_h.update(cx, |app, cx| {
                if let Some(emb) = &mut app.embedded {
                    emb.touch_activity();
                    let (_, cur, dur) = emb.playback_state();
                    let target = (cur - 5.0).max(0.0);
                    emb.seek_to(target);
                    app.online.detail.controls_visible = true;
                    app.online.detail.current_sec = target;
                    emb.show_hud(&format!("« -5s  {} / {}", clock(target), clock(dur)), false);
                    cx.notify();
                }
            })
        });
        let sf_h = home.clone();
        cx.on_action(move |_: &SeekForward, cx| {
            sf_h.update(cx, |app, cx| {
                if let Some(emb) = &mut app.embedded {
                    emb.touch_activity();
                    let (_, cur, dur) = emb.playback_state();
                    let target = if dur > 0.5 {
                        (cur + 5.0).min(dur - 0.5)
                    } else {
                        cur + 5.0
                    };
                    emb.seek_to(target);
                    app.online.detail.controls_visible = true;
                    app.online.detail.current_sec = target;
                    emb.show_hud(&format!("» +5s  {} / {}", clock(target), clock(dur)), false);
                    cx.notify();
                }
            })
        });
        let fs_h = home.clone();
        cx.on_action(move |_: &ToggleFullscreen, cx| {
            fs_h.update(cx, |app, cx| {
                if let Some(emb) = &app.embedded {
                    app.video_fullscreen = !app.video_fullscreen;
                    emb.set_fullscreen(app.video_fullscreen);
                    cx.notify();
                }
            })
        });
        let mute_h = home.clone();
        cx.on_action(move |_: &ToggleMute, cx| {
            mute_h.update(cx, |app, cx| {
                if let Some(emb) = &mut app.embedded {
                    app.online.detail.muted = !app.online.detail.muted;
                    emb.set_muted(app.online.detail.muted);
                    emb.show_hud(
                        if app.online.detail.muted { "已静音" } else { "取消静音" },
                        false,
                    );
                    cx.notify();
                }
            })
        });
        let vu_h = home.clone();
        cx.on_action(move |_: &VolumeUp, cx| {
            vu_h.update(cx, |app, cx| {
                if let Some(emb) = &mut app.embedded {
                    let vol = emb.adjust_volume(0.10);
                    app.online.detail.muted = vol <= 0.001;
                    emb.show_hud(&format!("音量 {}%", (vol * 100.0).round() as u32), false);
                    cx.notify();
                }
            })
        });
        let vd_h = home.clone();
        cx.on_action(move |_: &VolumeDown, cx| {
            vd_h.update(cx, |app, cx| {
                if let Some(emb) = &mut app.embedded {
                    let vol = emb.adjust_volume(-0.10);
                    app.online.detail.muted = vol <= 0.001;
                    emb.show_hud(&format!("音量 {}%", (vol * 100.0).round() as u32), false);
                    cx.notify();
                }
            })
        });
        let reload = home.clone();
        cx.on_action(move |_: &Reload, cx| {
            reload.update(cx, |app, cx| match app.tab {
                discover::ONLINE_DISCOVER => app.load_discover(true, cx),
                discover::ONLINE_BROWSE => app.load_browse(true, cx),
                discover::ONLINE_RANK => app.load_rank(true, cx),
                discover::ONLINE_SEARCH => {
                    let kw = app.online.search.keyword.clone();
                    if !kw.is_empty() {
                        app.run_search(kw, true, cx);
                    }
                }
                _ => {}
            })
        });
        let target = home.clone();
        cx.on_action(move |_: &Import, cx| target.update(cx, |home, cx| home.import(cx)));
        cx.on_action(move |_: &Find, cx| {
            home.update(cx, |home, _| {
                if let Some(window) = home.search.window() {
                    window.makeFirstResponder(Some(&home.search));
                }
            })
        });
        cx.activate(true);
    });
    Ok(())
}
