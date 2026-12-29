//! The AppKit boundary. Keep every native view and player on GPUI's main thread.
use block2::RcBlock;
use objc2::{AnyThread, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions as Resize, NSBackingStoreType, NSEvent, NSEventMask,
    NSSearchField, NSView, NSWindow, NSWindowStyleMask as Style,
};
use objc2_av_foundation::{AVPlayer, AVPlayerItem, AVPlayerItemStatus};
use objc2_av_kit::{AVPlaybackSpeed, AVPlayerView, AVPlayerViewControlsStyle};
use objc2_core_media::CMTime;
use objc2_foundation::{MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::Path;

use objc2::{DefinedClass, define_class, msg_send, sel};
use objc2::encode::{Encoding, RefEncode};
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSObject;
use std::cell::Cell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[repr(C)]
struct CGColor {
    _private: [u8; 0],
}

unsafe impl RefEncode for CGColor {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
}

define_class!(
    #[unsafe(super=NSObject)]
    #[name="HongguoSearchSubmit"]
    #[thread_kind=MainThreadOnly]
    #[ivars=Cell<bool>]
    pub struct SearchSubmit;

    impl SearchSubmit {
        #[unsafe(method(submit:))]
        fn submit(&self,_sender:&NSSearchField) {
            self.ivars().set(true);
        }
    }
);

impl SearchSubmit {
    pub fn attach(field: &NSSearchField) -> Retained<Self> {
        let this = Self::alloc(MainThreadMarker::new().unwrap()).set_ivars(Cell::new(false));
        field.setSendsWholeSearchString(true);
        // The native search control retains its target weakly. Home owns both.
        unsafe {
            let target: Retained<Self> = msg_send![super(this), init];
            field.setTarget(Some(&target));
            field.setAction(Some(sel!(submit:)));
            target
        }
    }
    pub fn take(&self) -> bool {
        self.ivars().replace(false)
    }
}

pub fn set_window_appearance(window: &gpui::Window, dark: bool) {
    let handle = HasWindowHandle::window_handle(window).unwrap();
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return;
    };
    unsafe {
        let view = raw.ns_view.cast::<NSView>().as_ref();
        if let Some(app_cls) = AnyClass::get(c"NSAppearance") {
            let name = NSString::from_str(if dark {
                "NSAppearanceNameDarkAqua"
            } else {
                "NSAppearanceNameAqua"
            });
            let appearance: *mut AnyObject = msg_send![app_cls, appearanceNamed: &*name];
            if !appearance.is_null() {
                let win: *mut AnyObject = msg_send![view, window];
                if !win.is_null() {
                    let _: () = msg_send![win, setAppearance: appearance];
                }
                let _: () = msg_send![view, setAppearance: appearance];
            }
        }
    }
}

pub fn search_field(window: &gpui::Window) -> Retained<NSSearchField> {
    set_window_appearance(window, true);
    let mtm = MainThreadMarker::new().expect("AppKit main thread");
    let handle = HasWindowHandle::window_handle(window).unwrap();
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        unreachable!()
    };
    // SAFETY: GPUI's borrowed AppKit handle points at its NSView for the
    // lifetime of this window. We never store the raw pointer.
    let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
    let bounds = view.bounds().size;
    let (y, vertical) = if view.isFlipped() {
        (16., Resize::ViewMaxYMargin)
    } else {
        (bounds.height - 42., Resize::ViewMinYMargin)
    };
    let field = NSSearchField::initWithFrame(
        NSSearchField::alloc(mtm),
        NSRect::new(NSPoint::new(bounds.width - 332., y), NSSize::new(208., 26.)),
    );
    field.setPlaceholderString(Some(&NSString::from_str("搜索短剧或演员（回车全站搜）")));
    field.setAutoresizingMask(Resize::ViewMinXMargin | vertical);
    view.addSubview(&field);
    field
}

pub struct Player {
    pub id: i64,
    window: Retained<NSWindow>,
    player: Retained<AVPlayer>,
    view: Retained<AVPlayerView>,
    resume: f64,
}

impl Player {
    pub fn open(
        id: i64,
        title: &str,
        path: &Path,
        resume: f64,
        dimensions: Option<(u32, u32)>,
    ) -> Result<Self, &'static str> {
        if !path.is_file() {
            return Err("找不到视频，请重新导入文件。");
        }
        let mtm = MainThreadMarker::new().ok_or("播放器需要在主线程启动")?;
        let url = NSURL::from_file_path(path).ok_or("无效的本地文件路径")?;
        let (win_w, win_h, min_w, min_h) = match dimensions {
            Some((w, h)) if h > w => {
                // Portrait short drama (e.g. 9:16): fit cleanly without huge side black bars.
                let target_h = 800.0_f64;
                let target_w = (target_h * (w as f64 / h as f64)).clamp(360.0, 560.0);
                (target_w, target_h, 280.0, 480.0)
            }
            Some((w, h)) if w > 0 && h > 0 => {
                let target_w = 880.0_f64;
                let target_h = (target_w * (h as f64 / w as f64)).clamp(360.0, 720.0);
                (target_w, target_h, 400.0, 225.0)
            }
            _ => (848.0, 477.0, 400.0, 225.0),
        };
        let rect = NSRect::new(NSPoint::new(0., 0.), NSSize::new(win_w, win_h));
        // SAFETY: these AVKit bindings require main-thread initialization,
        // valid file URLs and a retained owner for the window after close.
        unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect,
                Style::Titled | Style::Closable | Style::Resizable | Style::Miniaturizable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window.setContentMinSize(NSSize::new(min_w, min_h));
            window.setTitle(&NSString::from_str(title));
            let view = AVPlayerView::initWithFrame(AVPlayerView::alloc(mtm), rect);
            let player = AVPlayer::playerWithURL(&url, mtm);
            view.setPlayer(Some(&player));
            view.setControlsStyle(AVPlayerViewControlsStyle::Inline);
            view.setShowsFullScreenToggleButton(true);
            if objc2::available!(macos = 13.0) {
                let speeds = [0.75, 1., 1.25, 1.5, 2., 2.5, 3.].map(|rate| {
                    AVPlaybackSpeed::initWithRate_localizedName(
                        AVPlaybackSpeed::alloc(),
                        rate,
                        &NSString::from_str(&format!("{rate}×")),
                    )
                });
                view.setSpeeds(&NSArray::from_retained_slice(&speeds));
            }
            window.setContentView(Some(&view));
            window.center();
            window.makeKeyAndOrderFront(None);
            player.play();
            Ok(Self {
                id,
                window,
                player,
                view,
                resume,
            })
        }
    }

    pub fn closed(&self) -> bool {
        !self.window.isVisible()
            && !self.window.isMiniaturized()
            && !NSApplication::sharedApplication(MainThreadMarker::new().unwrap()).isHidden()
    }

    pub fn show(&self) {
        self.window.makeKeyAndOrderFront(None);
    }

    pub fn progress(&mut self) -> Result<Option<(f64, f64)>, &'static str> {
        // SAFETY: retained AVPlayer and its item are accessed only on the main thread.
        unsafe {
            let Some(item) = self.player.currentItem() else {
                return Ok(None);
            };
            match item.status() {
                AVPlayerItemStatus::Failed => {
                    return Err("无法解码此视频。请检查文件或换用 H.264 / HEVC 片源。");
                }
                AVPlayerItemStatus::ReadyToPlay => {}
                _ => return Ok(None),
            }
            let duration = item.duration().seconds();
            if !duration.is_finite() || duration <= 0. {
                return Ok(None);
            }
            if self.resume > 0. && self.resume < duration {
                self.player
                    .seekToTime(CMTime::new((self.resume * 600.) as i64, 600));
                self.resume = 0.;
                return Ok(None);
            }
            let t = self.player.currentTime().seconds();
            Ok((self.view.isReadyForDisplay() && t.is_finite() && t > 0.).then_some((t, duration)))
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: release the view's player before dropping its retained window.
        unsafe {
            self.player.pause();
            self.view.setPlayer(None);
        }
        if self.window.isVisible() || self.window.isMiniaturized() {
            self.window.close();
        }
    }
}

struct ScrollState {
    pending: Cell<i8>,
    last_trigger: Cell<Option<Instant>>,
    last_hover: Cell<Option<Instant>>,
    // Gesture state machine (L2): single-click vs double-click + 350ms long-press 2x speed
    mouse_down_at: Cell<Option<Instant>>,
    long_press_active: Cell<bool>,
    long_press_ended: Cell<bool>,
    pending_single_click_at: Cell<Option<Instant>>,
    pending_double_click: Cell<bool>,
    left: Cell<f64>,
    right_panel: Cell<f64>,
    top: Cell<f64>,
    bottom: Cell<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerGesture {
    None,
    SingleClick,
    DoubleClick,
    LongPressStart,
    LongPressEnd,
}

struct DanmakuLayerItem {
    layer: Retained<AnyObject>,
    expires_at: Instant,
}

/// Native `AVPlayerView` embedded directly inside the main GPUI window (desktop theater mode).
/// Uses an AppKit `NSEvent` local ScrollWheel monitor (fires BEFORE AVPlayerView internal subviews
/// can swallow events) for reliable wheel & trackpad episode switching + CoreAnimation slide effects
/// + hardware-accelerated CoreAnimation danmaku overlay.
pub struct EmbeddedPlayer {
    player: Retained<AVPlayer>,
    view: Retained<AVPlayerView>,
    host: Retained<NSView>,
    scroll_state: Rc<ScrollState>,
    scroll_monitor: Option<Retained<AnyObject>>,
    danmaku_layers: Vec<DanmakuLayerItem>,
    overlay_layer: Option<Retained<AnyObject>>,
    overlay_text: Option<(String, String, String, String)>,
    overlay_visible: bool,
    hud_layer: Option<Retained<AnyObject>>,
    hud_expires: Option<Instant>,
    hud_sticky: bool,
    ended_reported: bool,
    preferred_rate: f32,
    volume: f32,
}

impl EmbeddedPlayer {
    pub fn attach_url(
        window: &gpui::Window,
        left: f64,
        top: f64,
        right_panel: f64,
        bottom: f64,
        url_str: &str,
    ) -> Result<Self, &'static str> {
        let mtm = MainThreadMarker::new().ok_or("播放器需要在主线程启动")?;
        let url = NSURL::URLWithString(&NSString::from_str(url_str)).ok_or("无效的流地址")?;
        let handle = HasWindowHandle::window_handle(window).map_err(|_| "无法获取窗口句柄")?;
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return Err("非 AppKit 窗口");
        };
        // SAFETY: GPUI's borrowed AppKit handle points at its NSView for the lifetime of the window.
        let host: Retained<NSView> = unsafe {
            let v = raw.ns_view.cast::<NSView>().as_ref();
            Retained::retain(v as *const NSView as *mut NSView).ok_or("retain host NSView 失败")?
        };
        let frame = Self::calc_frame(&host, left, top, right_panel, bottom);

        let scroll_state = Rc::new(ScrollState {
            pending: Cell::new(0),
            last_trigger: Cell::new(None),
            last_hover: Cell::new(Some(Instant::now())),
            mouse_down_at: Cell::new(None),
            long_press_active: Cell::new(false),
            long_press_ended: Cell::new(false),
            pending_single_click_at: Cell::new(None),
            pending_double_click: Cell::new(false),
            left: Cell::new(left),
            right_panel: Cell::new(right_panel),
            top: Cell::new(top),
            bottom: Cell::new(bottom),
        });

        let st_for_block = scroll_state.clone();
        let host_for_block = host.clone();
        let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
            let event = unsafe { event_ptr.as_ref() };
            let ev_type = event.r#type();
            let loc = event.locationInWindow();
            let bounds = host_for_block.bounds().size;
            let in_video_area = loc.x >= st_for_block.left.get()
                && loc.x < (bounds.width - st_for_block.right_panel.get())
                && loc.y >= st_for_block.bottom.get()
                && loc.y < (bounds.height - st_for_block.top.get());

            // Always handle LeftMouseUp even if cursor drifted slightly outside video rect during long press
            if ev_type == objc2_app_kit::NSEventType::LeftMouseUp {
                let was_down = st_for_block.mouse_down_at.take();
                if st_for_block.long_press_active.replace(false) {
                    st_for_block.long_press_ended.set(true);
                    return event_ptr.as_ptr();
                }
                if was_down.is_some() && in_video_area {
                    let clicks: isize = unsafe { msg_send![event, clickCount] };
                    if clicks >= 2 {
                        st_for_block.pending_single_click_at.set(None);
                        st_for_block.pending_double_click.set(true);
                    } else {
                        st_for_block.pending_single_click_at.set(Some(Instant::now()));
                    }
                }
                return event_ptr.as_ptr();
            }

            if ev_type == objc2_app_kit::NSEventType::MouseMoved {
                st_for_block.last_hover.set(Some(Instant::now()));
                return event_ptr.as_ptr();
            }
            if !in_video_area {
                return event_ptr.as_ptr();
            }
            if ev_type == objc2_app_kit::NSEventType::LeftMouseDown {
                st_for_block.last_hover.set(Some(Instant::now()));
                st_for_block.mouse_down_at.set(Some(Instant::now()));
                return event_ptr.as_ptr();
            }
            let sdy: f64 = unsafe { msg_send![event, scrollingDeltaY] };
            let dy: f64 = unsafe { msg_send![event, deltaY] };
            let dir = if sdy <= -3.0 || dy <= -0.3 {
                1
            } else if sdy >= 3.0 || dy >= 0.3 {
                -1
            } else {
                0
            };
            if dir != 0 {
                let now = Instant::now();
                let ready = st_for_block
                    .last_trigger
                    .get()
                    .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(220));
                if ready {
                    st_for_block.last_trigger.set(Some(now));
                    st_for_block
                        .pending
                        .set(st_for_block.pending.get().saturating_add(dir));
                }
                // Consume scroll event over video stage
                return std::ptr::null_mut();
            }
            event_ptr.as_ptr()
        });

        unsafe {
            let scroll_monitor = NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::ScrollWheel
                    | NSEventMask::MouseMoved
                    | NSEventMask::LeftMouseDown
                    | NSEventMask::LeftMouseUp,
                &block,
            );
            let view = AVPlayerView::initWithFrame(AVPlayerView::alloc(mtm), frame);
            let _: () = msg_send![&*view, setWantsLayer: true];
            let root_layer: *mut AnyObject = msg_send![&*view, layer];
            if !root_layer.is_null() {
                let _: () = msg_send![root_layer, setMasksToBounds: true];
            }
            let player = AVPlayer::playerWithURL(&url, mtm);
            view.setPlayer(Some(&player));
            // Hide bulky native AVKit controls so our unified sleek GPUI control bar owns the chrome.
            view.setControlsStyle(AVPlayerViewControlsStyle::None);
            host.addSubview(&view);
            player.play();
            Ok(Self {
                player,
                view,
                host,
                scroll_state,
                scroll_monitor,
                danmaku_layers: Vec::new(),
                overlay_layer: None,
                overlay_text: None,
                overlay_visible: true,
                hud_layer: None,
                hud_expires: None,
                hud_sticky: false,
                ended_reported: false,
                preferred_rate: 1.0,
                volume: 1.0,
            })
        }
    }

    pub fn touch_activity(&self) {
        self.scroll_state.last_hover.set(Some(Instant::now()));
    }

    pub fn is_mouse_recently_active(&self) -> bool {
        self.scroll_state
            .last_hover
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    }

    pub fn poll_scroll(&self) -> i8 {
        self.scroll_state.pending.replace(0)
    }

    /// Poll L2 video-stage gestures (single-click with 220ms double-click debounce,
    /// double-click fullscreen, and 350ms long-press temporary 2.0x speed).
    pub fn poll_gesture(&mut self) -> PlayerGesture {
        if self.scroll_state.long_press_ended.replace(false) {
            return PlayerGesture::LongPressEnd;
        }
        if let Some(down_at) = self.scroll_state.mouse_down_at.get()
            && !self.scroll_state.long_press_active.get()
            && down_at.elapsed() >= Duration::from_millis(350)
        {
            self.scroll_state.long_press_active.set(true);
            self.scroll_state.pending_single_click_at.set(None);
            return PlayerGesture::LongPressStart;
        }
        if self.scroll_state.pending_double_click.replace(false) {
            return PlayerGesture::DoubleClick;
        }
        if let Some(clicked_at) = self.scroll_state.pending_single_click_at.get()
            && clicked_at.elapsed() >= Duration::from_millis(220)
        {
            self.scroll_state.pending_single_click_at.set(None);
            return PlayerGesture::SingleClick;
        }
        PlayerGesture::None
    }

    pub fn set_temp_speed(&self, active: bool) {
        unsafe {
            if active {
                if self.player.rate() > 0.05 {
                    self.player.setRate(2.0);
                }
            } else if self.player.rate() > 0.05 {
                self.player.setRate(self.preferred_rate.max(0.5));
            }
        }
    }

    pub fn adjust_volume(&mut self, delta: f32) -> f32 {
        self.volume = (self.volume + delta).clamp(0.0, 1.0);
        unsafe {
            self.player.setMuted(self.volume <= 0.001);
            self.player.setVolume(self.volume);
        }
        self.volume
    }

    pub fn is_buffering(&self) -> bool {
        unsafe {
            // AVPlayerTimeControlStatusWaitingToPlayAtSpecifiedRate == 1
            let status: isize = msg_send![&*self.player, timeControlStatus];
            status == 1
        }
    }

    /// Render a centered (or top-centered when sticky) translucent CoreAnimation HUD pill
    /// with a dedicated outer rounded backdrop CALayer and vertically centered inner CATextLayer.
    pub fn show_hud(&mut self, text: &str, sticky: bool) {
        self.clear_hud();
        if text.is_empty() {
            return;
        }
        unsafe {
            let root: *mut AnyObject = msg_send![&*self.view, layer];
            if root.is_null() {
                return;
            }
            let Some(layer_cls) = AnyClass::get(c"CALayer") else {
                return;
            };
            let Some(text_cls) = AnyClass::get(c"CATextLayer") else {
                return;
            };
            let Some(ns_color_cls) = AnyClass::get(c"NSColor") else {
                return;
            };
            let pill_ptr: *mut AnyObject = msg_send![layer_cls, layer];
            let Some(pill) = Retained::retain(pill_ptr) else {
                return;
            };
            let tl_ptr: *mut AnyObject = msg_send![text_cls, layer];
            if tl_ptr.is_null() {
                return;
            }

            let bounds = self.view.bounds().size;
            let is_flipped = self.view.isFlipped();
            let w = ((text.chars().count() as f64) * 14.0 + 36.0).clamp(112.0, 320.0);
            let h = 38.0_f64;
            let text_h = 20.0_f64;
            let x = ((bounds.width - w) * 0.5).max(8.0);
            let y = if sticky {
                if is_flipped {
                    24.0
                } else {
                    (bounds.height - 24.0 - h).max(24.0)
                }
            } else {
                (bounds.height - h) * 0.5
            };

            let _: () = msg_send![&*pill, setFrame: NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))];
            let _: () = msg_send![&*pill, setZPosition: 120.0_f64];
            let _: () = msg_send![&*pill, setCornerRadius: h * 0.5];
            let bg_ns: *mut AnyObject =
                msg_send![ns_color_cls, colorWithWhite: 0.08_f64, alpha: 0.80_f64];
            if !bg_ns.is_null() {
                let cg_bg: *mut CGColor = msg_send![bg_ns, CGColor];
                if !cg_bg.is_null() {
                    let _: () = msg_send![&*pill, setBackgroundColor: cg_bg];
                }
            }

            let ns_s = NSString::from_str(text);
            let _: () = msg_send![tl_ptr, setString: &*ns_s];
            let _: () = msg_send![tl_ptr, setFontSize: 14.0_f64];
            let _: () = msg_send![tl_ptr, setContentsScale: 2.0_f64];
            let align = NSString::from_str("center");
            let _: () = msg_send![tl_ptr, setAlignmentMode: &*align];
            let white_ns: *mut AnyObject = msg_send![ns_color_cls, whiteColor];
            if !white_ns.is_null() {
                let cg_w: *mut CGColor = msg_send![white_ns, CGColor];
                if !cg_w.is_null() {
                    let _: () = msg_send![tl_ptr, setForegroundColor: cg_w];
                }
            }
            // Vertically center text inside the pill container
            let text_y = (h - text_h) * 0.5 - 1.0;
            let _: () = msg_send![tl_ptr, setFrame: NSRect::new(NSPoint::new(0.0, text_y), NSSize::new(w, text_h))];
            let _: () = msg_send![&*pill, addSublayer: tl_ptr];
            let _: () = msg_send![root, addSublayer: &*pill];

            self.hud_layer = Some(pill);
            self.hud_sticky = sticky;
            self.hud_expires = (!sticky).then(|| Instant::now() + Duration::from_millis(1200));
        }
    }

    pub fn clear_hud(&mut self) {
        self.hud_sticky = false;
        self.hud_expires = None;
        if let Some(layer) = self.hud_layer.take() {
            unsafe {
                let _: () = msg_send![&*layer, removeFromSuperlayer];
            }
        }
    }

    pub fn tick_hud(&mut self) {
        if let Some(exp) = self.hud_expires
            && Instant::now() >= exp
        {
            self.clear_hud();
        }
    }

    pub fn current_time_ms(&self) -> Option<u64> {
        unsafe {
            let item = self.player.currentItem()?;
            if item.status() != AVPlayerItemStatus::ReadyToPlay {
                return None;
            }
            let t = self.player.currentTime().seconds();
            (t.is_finite() && t >= 0.0).then_some((t * 1000.0) as u64)
        }
    }

    /// Remove expired danmaku layers to keep memory and CoreAnimation tree minimal.
    pub fn prune_danmaku(&mut self) {
        let now = Instant::now();
        self.danmaku_layers.retain(|item| {
            if now >= item.expires_at {
                unsafe {
                    let _: () = msg_send![&*item.layer, removeFromSuperlayer];
                }
                false
            } else {
                true
            }
        });
    }

    /// Clear all active on-screen danmaku immediately (on episode switch or toggle off).
    pub fn clear_danmaku(&mut self) {
        for item in self.danmaku_layers.drain(..) {
            unsafe {
                let _: () = msg_send![&*item.layer, removeFromSuperlayer];
            }
        }
    }

    /// Render one hardware-accelerated scrolling danmaku line across the top area of the video stage
    /// using native `CATextLayer` + `CABasicAnimation` (zero CPU redraw, mouse-transparent).
    pub fn emit_danmaku(&mut self, text: &str, lane: usize) {
        self.prune_danmaku();
        if text.is_empty() || self.danmaku_layers.len() >= 32 {
            return;
        }
        unsafe {
            let root: *mut AnyObject = msg_send![&*self.view, layer];
            if root.is_null() {
                return;
            }
            let Some(text_cls) = AnyClass::get(c"CATextLayer") else {
                return;
            };
            let Some(anim_cls) = AnyClass::get(c"CABasicAnimation") else {
                return;
            };
            let Some(ns_color_cls) = AnyClass::get(c"NSColor") else {
                return;
            };
            let layer_ptr: *mut AnyObject = msg_send![text_cls, layer];
            let Some(layer) = Retained::retain(layer_ptr) else {
                return;
            };

            let bounds = self.view.bounds().size;
            let char_count = text.chars().count().min(60) as f64;
            let text_w = (char_count * 17.0 + 24.0).max(80.0);
            let text_h = 24.0_f64;
            // Place in 6 lanes across upper 22..180px of video stage (AppKit layer y=0 is bottom unless flipped)
            let is_flipped = self.view.isFlipped();
            let lane_offset = 24.0 + (lane % 6) as f64 * 28.0;
            let y = if is_flipped {
                lane_offset
            } else {
                (bounds.height - lane_offset - text_h).max(40.0)
            };

            let ns_str = NSString::from_str(text);
            let _: () = msg_send![&*layer, setString: &*ns_str];
            let _: () = msg_send![&*layer, setFontSize: 18.0_f64];
            let _: () = msg_send![&*layer, setContentsScale: 2.0_f64];
            let _: () = msg_send![&*layer, setZPosition: 100.0_f64];
            let _: () = msg_send![&*layer, setOpacity: 0.85_f32];
            let _: () = msg_send![&*layer, setShadowOpacity: 0.95_f32];
            let _: () = msg_send![&*layer, setShadowRadius: 2.5_f64];
            let white_ns: *mut AnyObject = msg_send![ns_color_cls, whiteColor];
            if !white_ns.is_null() {
                let cg_white: *mut CGColor = msg_send![white_ns, CGColor];
                if !cg_white.is_null() {
                    let _: () = msg_send![&*layer, setForegroundColor: cg_white];
                }
            }
            let black_ns: *mut AnyObject = msg_send![ns_color_cls, blackColor];
            if !black_ns.is_null() {
                let cg_black: *mut CGColor = msg_send![black_ns, CGColor];
                if !cg_black.is_null() {
                    let _: () = msg_send![&*layer, setShadowColor: cg_black];
                }
            }

            let start_x = bounds.width + text_w * 0.5;
            let end_x = -text_w * 0.5;
            let frame = NSRect::new(NSPoint::new(end_x, y), NSSize::new(text_w, text_h));
            let _: () = msg_send![&*layer, setFrame: frame];

            let key_path = NSString::from_str("position.x");
            let anim: *mut AnyObject = msg_send![anim_cls, animationWithKeyPath: &*key_path];
            if !anim.is_null() {
                if let Some(num_cls) = AnyClass::get(c"NSNumber") {
                    let from_v: *mut AnyObject = msg_send![num_cls, numberWithDouble: start_x];
                    let to_v: *mut AnyObject = msg_send![num_cls, numberWithDouble: end_x];
                    let _: () = msg_send![anim, setFromValue: from_v];
                    let _: () = msg_send![anim, setToValue: to_v];
                }
                let _: () = msg_send![anim, setDuration: 6.5_f64];
                let anim_key = NSString::from_str("danmakuSlide");
                let _: () = msg_send![&*layer, addAnimation: anim, forKey: &*anim_key];
            }

            let _: () = msg_send![root, addSublayer: &*layer];
            self.danmaku_layers.push(DanmakuLayerItem {
                layer,
                expires_at: Instant::now() + Duration::from_millis(6600),
            });
        }
    }

    /// Immediate 0ms slide feedback when the user flicks the wheel/trackpad,
    /// before the new stream arrives.
    pub fn trigger_slide(&self, direction: i8) {
        self.apply_slide_transition(direction);
    }

    fn apply_slide_transition(&self, direction: i8) {
        if direction == 0 {
            return;
        }
        unsafe {
            let layer: *mut AnyObject = msg_send![&*self.view, layer];
            if layer.is_null() {
                return;
            }
            let Some(cls) = AnyClass::get(c"CATransition") else {
                return;
            };
            let tr: *mut AnyObject = msg_send![cls, animation];
            if tr.is_null() {
                return;
            }
            let kind = NSString::from_str("push");
            // Next episode (+1) slides in from bottom (pushing old up); prev (-1) slides in from top
            let subtype = NSString::from_str(if direction > 0 { "fromBottom" } else { "fromTop" });
            let _: () = msg_send![tr, setType: &*kind];
            let _: () = msg_send![tr, setSubtype: &*subtype];
            let _: () = msg_send![tr, setDuration: 0.28_f64];
            if let Some(tf_cls) = AnyClass::get(c"CAMediaTimingFunction") {
                let ease = NSString::from_str("easeInEaseOut");
                let tf: *mut AnyObject = msg_send![tf_cls, functionWithName: &*ease];
                if !tf.is_null() {
                    let _: () = msg_send![tr, setTimingFunction: tf];
                }
            }
            let key = NSString::from_str("episodeSlide");
            let _: () = msg_send![layer, addAnimation: tr, forKey: &*key];
        }
    }

    fn calc_frame(host: &NSView, left: f64, top: f64, right_panel: f64, bottom: f64) -> NSRect {
        let bounds = host.bounds().size;
        let w = (bounds.width - left - right_panel).max(240.0);
        let h = (bounds.height - top - bottom).max(200.0);
        let y = if host.isFlipped() { top } else { bottom };
        NSRect::new(NSPoint::new(left, y), NSSize::new(w, h))
    }

    /// Remove the bottom-left story metadata overlay (used in theater mode or on cleanup).
    pub fn clear_story_overlay(&mut self) {
        self.overlay_text = None;
        if let Some(layer) = self.overlay_layer.take() {
            unsafe {
                let _: () = msg_send![&*layer, removeFromSuperlayer];
            }
        }
    }

    /// Render the Discover-page story info (episode/heat, bold title, #tags, collection pill)
    /// directly over the bottom-left corner of the video stage via CoreAnimation layers,
    /// matching the immersed desktop player layout with zero extra chrome below the video.
    pub fn set_story_overlay(
        &mut self,
        ep_line: &str,
        title: &str,
        tags_line: &str,
        collection_line: &str,
    ) {
        self.overlay_text = Some((
            ep_line.to_string(),
            title.to_string(),
            tags_line.to_string(),
            collection_line.to_string(),
        ));
        self.scroll_state.last_hover.set(Some(Instant::now()));
        self.overlay_visible = true;
        self.rebuild_story_overlay();
    }

    /// Auto-hide the story overlay 3 seconds after playback starts or mouse goes idle;
    /// keep it visible when paused, seeking, drawer open, or mouse hovered over video.
    /// `force_hidden` (Feed clean-screen mode) always hides it.
    pub fn update_overlay_visibility(&mut self, keep_visible: bool, force_hidden: bool) {
        let Some(ref layer) = self.overlay_layer else {
            return;
        };
        let is_playing = unsafe { self.player.rate() > 0.05 };
        let recently_active = self
            .scroll_state
            .last_hover
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        let should_show = !force_hidden && (keep_visible || !is_playing || recently_active);
        if should_show != self.overlay_visible {
            self.overlay_visible = should_show;
            let alpha: f32 = if should_show { 1.0 } else { 0.0 };
            unsafe {
                let _: () = msg_send![&**layer, setOpacity: alpha];
            }
        }
    }

    fn rebuild_story_overlay(&mut self) {
        if let Some(old) = self.overlay_layer.take() {
            unsafe {
                let _: () = msg_send![&*old, removeFromSuperlayer];
            }
        }
        let Some((ep_line, title, tags_line, collection_line)) = self.overlay_text.clone() else {
            return;
        };
        unsafe {
            let root: *mut AnyObject = msg_send![&*self.view, layer];
            if root.is_null() {
                return;
            }
            let Some(layer_cls) = AnyClass::get(c"CALayer") else {
                return;
            };
            let Some(text_cls) = AnyClass::get(c"CATextLayer") else {
                return;
            };
            let Some(ns_color_cls) = AnyClass::get(c"NSColor") else {
                return;
            };
            let container_ptr: *mut AnyObject = msg_send![layer_cls, layer];
            let Some(container) = Retained::retain(container_ptr) else {
                return;
            };

            let bounds = self.view.bounds().size;
            let is_flipped = self.view.isFlipped();
            let box_h = 132.0_f64;
            let box_w = (bounds.width - 32.0).max(260.0);
            let box_y = if is_flipped {
                (bounds.height - box_h - 8.0).max(0.0)
            } else {
                8.0
            };
            let cframe = NSRect::new(NSPoint::new(16.0, box_y), NSSize::new(box_w, box_h));
            let _: () = msg_send![&*container, setFrame: cframe];
            let _: () = msg_send![&*container, setZPosition: 90.0_f64];

            // Subtle dark gradient backdrop for readability over bright video scenes
            if let Some(grad_cls) = AnyClass::get(c"CAGradientLayer") {
                let grad_ptr: *mut AnyObject = msg_send![grad_cls, layer];
                if !grad_ptr.is_null() {
                    let gframe = NSRect::new(
                        NSPoint::new(-16.0, -8.0),
                        NSSize::new(bounds.width + 32.0, box_h + 36.0),
                    );
                    let _: () = msg_send![grad_ptr, setFrame: gframe];
                    let clear_ns: *mut AnyObject = msg_send![ns_color_cls, colorWithWhite: 0.0_f64, alpha: 0.0_f64];
                    let dark_ns: *mut AnyObject = msg_send![ns_color_cls, colorWithWhite: 0.0_f64, alpha: 0.72_f64];
                    if !clear_ns.is_null() && !dark_ns.is_null() {
                        let cg_clear: *mut CGColor = msg_send![clear_ns, CGColor];
                        let cg_dark: *mut CGColor = msg_send![dark_ns, CGColor];
                        if let Some(arr_cls) = AnyClass::get(c"NSArray") {
                            let pair = if is_flipped {
                                [cg_clear as *mut AnyObject, cg_dark as *mut AnyObject]
                            } else {
                                [cg_dark as *mut AnyObject, cg_clear as *mut AnyObject]
                            };
                            let colors: *mut AnyObject = msg_send![
                                arr_cls,
                                arrayWithObjects: pair.as_ptr(),
                                count: 2usize
                            ];
                            if !colors.is_null() {
                                let _: () = msg_send![grad_ptr, setColors: colors];
                            }
                        }
                    }
                    let _: () = msg_send![&*container, addSublayer: grad_ptr];
                }
            }

            let add_text = |text: &str,
                            x: f64,
                            y_from_bottom: f64,
                            w: f64,
                            h: f64,
                            size: f64,
                            r: f64,
                            g: f64,
                            b: f64,
                            bg_alpha: f64| {
                if text.is_empty() {
                    return;
                }
                let tl_ptr: *mut AnyObject = msg_send![text_cls, layer];
                if tl_ptr.is_null() {
                    return;
                }
                let y = if is_flipped {
                    box_h - y_from_bottom - h
                } else {
                    y_from_bottom
                };
                let ns_s = NSString::from_str(text);
                let _: () = msg_send![tl_ptr, setString: &*ns_s];
                let _: () = msg_send![tl_ptr, setFontSize: size];
                let _: () = msg_send![tl_ptr, setContentsScale: 2.0_f64];
                let _: () = msg_send![tl_ptr, setShadowOpacity: 0.85_f32];
                let _: () = msg_send![tl_ptr, setShadowRadius: 2.0_f64];
                let col_ns: *mut AnyObject = msg_send![ns_color_cls, colorWithRed: r, green: g, blue: b, alpha: 1.0_f64];
                if !col_ns.is_null() {
                    let cg_col: *mut CGColor = msg_send![col_ns, CGColor];
                    if !cg_col.is_null() {
                        let _: () = msg_send![tl_ptr, setForegroundColor: cg_col];
                    }
                }
                if bg_alpha > 0.0 {
                    let bg_ns: *mut AnyObject = msg_send![ns_color_cls, colorWithWhite: 0.1_f64, alpha: bg_alpha];
                    if !bg_ns.is_null() {
                        let cg_bg: *mut CGColor = msg_send![bg_ns, CGColor];
                        if !cg_bg.is_null() {
                            let _: () = msg_send![tl_ptr, setBackgroundColor: cg_bg];
                            let _: () = msg_send![tl_ptr, setCornerRadius: 6.0_f64];
                        }
                    }
                }
                let f = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
                let _: () = msg_send![tl_ptr, setFrame: f];
                let _: () = msg_send![&*container, addSublayer: tl_ptr];
            };

            let col_w = ((collection_line.chars().count() as f64) * 13.0 + 28.0).min(box_w);
            add_text(&collection_line, 0.0, 4.0, col_w, 24.0, 12.0, 0.94, 0.94, 0.97, 0.55);
            add_text(&tags_line, 0.0, 34.0, box_w, 20.0, 12.0, 0.92, 0.68, 0.30, 0.0);
            add_text(&title, 0.0, 56.0, box_w, 34.0, 23.0, 1.0, 1.0, 1.0, 0.0);
            add_text(&ep_line, 0.0, 94.0, box_w, 20.0, 12.0, 0.82, 0.82, 0.88, 0.0);

            let _: () = msg_send![root, addSublayer: &*container];
            self.overlay_layer = Some(container);
        }
    }

    /// Keep the embedded AVPlayerView aligned when the user resizes the desktop window.
    pub fn sync_layout(&mut self, left: f64, top: f64, right_panel: f64, bottom: f64) {
        self.scroll_state.left.set(left);
        self.scroll_state.top.set(top);
        self.scroll_state.right_panel.set(right_panel);
        self.scroll_state.bottom.set(bottom);
        let frame = Self::calc_frame(&self.host, left, top, right_panel, bottom);
        let prev = self.view.frame();
        self.view.setFrame(frame);
        if self.overlay_text.is_some()
            && ((prev.size.width - frame.size.width).abs() > 1.0
                || (prev.size.height - frame.size.height).abs() > 1.0)
        {
            self.rebuild_story_overlay();
        }
    }

    pub fn pause(&self) {
        unsafe {
            self.player.pause();
        }
    }

    pub fn toggle_play_pause(&self) {
        unsafe {
            if self.player.rate() > 0.05 {
                self.player.pause();
            } else {
                self.player.setRate(self.preferred_rate.max(0.5));
            }
        }
    }

    pub fn set_rate(&mut self, rate: f32) {
        self.preferred_rate = rate.clamp(0.5, 3.0);
        unsafe {
            if self.player.rate() > 0.05 {
                self.player.setRate(self.preferred_rate);
            }
        }
    }

    pub fn set_muted(&self, muted: bool) {
        unsafe {
            self.player.setMuted(muted);
        }
    }

    pub fn seek_to(&self, seconds: f64) {
        if !seconds.is_finite() || seconds < 0.0 {
            return;
        }
        unsafe {
            let t = CMTime::new((seconds * 600.0) as i64, 600);
            self.player.seekToTime(t);
        }
    }

    pub fn is_window_fullscreen(&self) -> bool {
        unsafe {
            let win: *mut AnyObject = msg_send![&*self.host, window];
            if win.is_null() {
                return false;
            }
            let mask: usize = msg_send![win, styleMask];
            // NSWindowStyleMaskFullScreen = 1 << 14
            (mask & (1 << 14)) != 0
        }
    }

    pub fn set_fullscreen(&self, want: bool) {
        if self.is_window_fullscreen() != want {
            self.toggle_fullscreen();
        }
    }

    pub fn toggle_fullscreen(&self) {
        unsafe {
            let win: *mut AnyObject = msg_send![&*self.host, window];
            if !win.is_null() {
                let nil: *mut AnyObject = std::ptr::null_mut();
                let _: () = msg_send![win, toggleFullScreen: nil];
            }
        }
    }

    /// Returns `(is_playing, current_seconds, duration_seconds)` for the custom GPUI progress bar.
    pub fn playback_state(&self) -> (bool, f64, f64) {
        unsafe {
            let playing = self.player.rate() > 0.05;
            let Some(item) = self.player.currentItem() else {
                return (playing, 0.0, 0.0);
            };
            let cur = self.player.currentTime().seconds();
            let dur = item.duration().seconds();
            let cur = if cur.is_finite() && cur >= 0.0 { cur } else { 0.0 };
            let dur = if dur.is_finite() && dur > 0.0 { dur } else { 0.0 };
            (playing, cur.min(dur.max(cur)), dur)
        }
    }

    /// Switch video scaling mode for macOS widescreen viewing:
    /// 0 = Aspect Fit (full portrait frame), 1 = Aspect Fill (widescreen fill, no black bars), 2 = Stretch.
    pub fn set_gravity(&self, mode: u8) {
        let key = match mode {
            1 => "AVLayerVideoGravityResizeAspectFill",
            2 => "AVLayerVideoGravityResize",
            _ => "AVLayerVideoGravityResizeAspect",
        };
        let ns = NSString::from_str(key);
        unsafe {
            let _: () = msg_send![&self.view, setVideoGravity: &*ns];
        }
    }

    /// Seamlessly replace the current item with a streaming URL (preserves playback speed).
    pub fn load_url(&mut self, url_str: &str) -> Result<(), &'static str> {
        let url = NSURL::URLWithString(&NSString::from_str(url_str)).ok_or("无效的流地址")?;
        let mtm = MainThreadMarker::new().ok_or("需要在主线程切换剧集")?;
        unsafe {
            let item = AVPlayerItem::playerItemWithURL(&url, mtm);
            self.player.replaceCurrentItemWithPlayerItem(Some(&item));
            if (self.preferred_rate - 1.0).abs() > 0.05 {
                self.player.setRate(self.preferred_rate);
            } else {
                self.player.play();
            }
        }
        self.ended_reported = false;
        Ok(())
    }

    /// Returns `true` once when the current episode finishes playback (for auto-next).
    pub fn poll_ended(&mut self) -> bool {
        if self.ended_reported {
            return false;
        }
        unsafe {
            let Some(item) = self.player.currentItem() else {
                return false;
            };
            if item.status() != AVPlayerItemStatus::ReadyToPlay {
                return false;
            }
            let dur = item.duration().seconds();
            let cur = self.player.currentTime().seconds();
            if dur.is_finite() && dur > 1.0 && cur.is_finite() && cur + 0.35 >= dur {
                self.ended_reported = true;
                return true;
            }
        }
        false
    }
}

impl Drop for EmbeddedPlayer {
    fn drop(&mut self) {
        self.clear_danmaku();
        self.clear_story_overlay();
        self.clear_hud();
        if let Some(mon) = self.scroll_monitor.take() {
            unsafe {
                NSEvent::removeMonitor(&mon);
            }
        }
        unsafe {
            self.player.pause();
            self.view.setPlayer(None);
            self.view.removeFromSuperview();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn danmaku_cgcolor_and_ca_signatures_valid() {
        unsafe {
            let text_cls = AnyClass::get(c"CATextLayer").expect("CATextLayer");
            let anim_cls = AnyClass::get(c"CABasicAnimation").expect("CABasicAnimation");
            let ns_color_cls = AnyClass::get(c"NSColor").expect("NSColor");
            let num_cls = AnyClass::get(c"NSNumber").expect("NSNumber");

            let layer_ptr: *mut AnyObject = msg_send![text_cls, layer];
            let layer = Retained::retain(layer_ptr).expect("retain layer");
            let ns_str = NSString::from_str("弹幕测试");
            let _: () = msg_send![&*layer, setString: &*ns_str];
            let _: () = msg_send![&*layer, setFontSize: 16.0_f64];
            let _: () = msg_send![&*layer, setContentsScale: 2.0_f64];
            let _: () = msg_send![&*layer, setZPosition: 100.0_f64];
            let _: () = msg_send![&*layer, setShadowOpacity: 0.9_f32];
            let _: () = msg_send![&*layer, setShadowRadius: 2.0_f64];

            let white_ns: *mut AnyObject = msg_send![ns_color_cls, whiteColor];
            let cg_white: *mut CGColor = msg_send![white_ns, CGColor];
            assert!(!cg_white.is_null());
            let _: () = msg_send![&*layer, setForegroundColor: cg_white];

            let black_ns: *mut AnyObject = msg_send![ns_color_cls, blackColor];
            let cg_black: *mut CGColor = msg_send![black_ns, CGColor];
            assert!(!cg_black.is_null());
            let _: () = msg_send![&*layer, setShadowColor: cg_black];

            let frame = NSRect::new(NSPoint::new(0.0, 24.0), NSSize::new(120.0, 24.0));
            let _: () = msg_send![&*layer, setFrame: frame];

            let key_path = NSString::from_str("position.x");
            let anim: *mut AnyObject = msg_send![anim_cls, animationWithKeyPath: &*key_path];
            assert!(!anim.is_null());
            let from_v: *mut AnyObject = msg_send![num_cls, numberWithDouble: 500.0_f64];
            let to_v: *mut AnyObject = msg_send![num_cls, numberWithDouble: -100.0_f64];
            let _: () = msg_send![anim, setFromValue: from_v];
            let _: () = msg_send![anim, setToValue: to_v];
            let _: () = msg_send![anim, setDuration: 6.5_f64];
            let anim_key = NSString::from_str("danmakuSlide");
            let _: () = msg_send![&*layer, addAnimation: anim, forKey: &*anim_key];

            // Verify CAGradientLayer + NSArray arrayWithObjects:count: signatures for story overlay
            let grad_cls = AnyClass::get(c"CAGradientLayer").expect("CAGradientLayer");
            let arr_cls = AnyClass::get(c"NSArray").expect("NSArray");
            let grad_ptr: *mut AnyObject = msg_send![grad_cls, layer];
            assert!(!grad_ptr.is_null());
            let clear_ns: *mut AnyObject = msg_send![ns_color_cls, colorWithWhite: 0.0_f64, alpha: 0.0_f64];
            let dark_ns: *mut AnyObject = msg_send![ns_color_cls, colorWithWhite: 0.0_f64, alpha: 0.72_f64];
            let cg_clear: *mut CGColor = msg_send![clear_ns, CGColor];
            let cg_dark: *mut CGColor = msg_send![dark_ns, CGColor];
            let pair = [cg_dark as *mut AnyObject, cg_clear as *mut AnyObject];
            let colors: *mut AnyObject = msg_send![arr_cls, arrayWithObjects: pair.as_ptr(), count: 2usize];
            assert!(!colors.is_null());
            let _: () = msg_send![grad_ptr, setColors: colors];
        }
    }
}
