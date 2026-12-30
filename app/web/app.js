(() => {
  const invoke = (cmd, args = {}) => {
    const t = window.__TAURI__;
    if (t && t.core && typeof t.core.invoke === "function") {
      return t.core.invoke(cmd, args);
    }
    return Promise.reject(new Error("未检测到 Tauri 运行环境"));
  };

  const $ = (id) => document.getElementById(id);

  const state = {
    tab: "discover",
    proxyOrigin: "",
    discover: {
      channel: "16",
      items: [],
      currentIdx: 0,
      nextOffset: 0,
      sessionId: "",
      browseFallbackOffset: 0,
      browseFallbackSession: "",
      hasMore: true,
      loading: false,
      playToken: 0,
      autoNext: true,
      quality: localStorage.getItem("hg:quality") || "",
      rate: Number(localStorage.getItem("hg:rate") || "1") || 1,
      danmakuEnabled: localStorage.getItem("hg:danmaku") !== "0",
      danmakuItems: [],
      danmakuCursor: 0,
      danmakuLane: 0,
      favSet: new Set(),
      likeSet: new Set(JSON.parse(localStorage.getItem("hg:likes") || "[]")),
      currentDetail: null,
      currentEpIndex: 0,
      seriesLock: false,
      stats: { digg: 0, comment: 0, follow: 0, vid: "", seriesId: "" },
    },
    comments: {
      open: false,
      mode: "episode",
      seriesId: "",
      vid: "",
      items: [],
      cursor: "",
      hasMore: false,
      loading: false,
    },
    browse: { panel: [], filters: {}, items: [], nextOffset: 0, sessionId: "", hasMore: false, loading: false },
    rank: { tabs: [], tabIdx: 0, subIdx: 0, items: [], nextOffset: 0, sessionId: "", rankVersion: "", hasMore: false, loading: false },
    search: { query: "", items: [], nextOffset: 0, searchId: "", hasMore: false, loading: false },
    library: { mode: "history", history: [], favorites: [] },
    player: {
      open: false,
      seriesId: "",
      title: "",
      cover: "",
      episodes: [],
      epIndex: 0,
      chunkIdx: 0,
      quality: localStorage.getItem("hg:quality") || "",
      rate: Number(localStorage.getItem("hg:rate") || "1") || 1,
      autoNext: true,
      playToken: 0,
    },
  };

  let toastTimer = null;
  function toast(msg) {
    const el = $("toast");
    el.textContent = msg;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.hidden = true; }, 2600);
  }

  function esc(s) {
    return String(s || "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  // ---- 跨平台封面加载与 Web Worker 后台 HEIC 解码（零阻塞主线程） ----
  const coverCache = new Map();
  const coverInflight = new Map();
  const pageCache = { discover: new Map(), browse: new Map(), rank: new Map() };
  let heifDecoderInstance = null;

  // 2 线程 Worker 池并行后台解码 HEIC，彻底避免切页卡顿
  const WORKER_COUNT = 2;
  const heicWorkers = [];
  const workerPending = new Map();
  let workerSeq = 0;
  let workerRR = 0;
  let workerReady = false;

  try {
    for (let i = 0; i < WORKER_COUNT; i++) {
      const w = new Worker("heic-worker.js");
      w.onmessage = (e) => {
        const msg = e.data || {};
        const p = workerPending.get(msg.id);
        if (!p) return;
        workerPending.delete(msg.id);
        if (msg.error) p.reject(new Error(msg.error));
        else p.resolve(msg);
      };
      w.onerror = () => { workerReady = false; };
      heicWorkers.push(w);
    }
    workerReady = heicWorkers.length > 0;
  } catch {
    workerReady = false;
  }

  function decodeHeicViaWorker(u8) {
    return new Promise((resolve, reject) => {
      const id = ++workerSeq;
      const copy = u8.buffer.slice(u8.byteOffset, u8.byteOffset + u8.byteLength);
      workerPending.set(id, { resolve, reject });
      const w = heicWorkers[workerRR++ % heicWorkers.length];
      w.postMessage({ id, buffer: copy }, [copy]);
    }).then(async ({ width, height, rgba }) => {
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = height;
      const ctx = canvas.getContext("2d");
      const imageData = new ImageData(new Uint8ClampedArray(rgba), width, height);
      ctx.putImageData(imageData, 0, 0);
      const blob = await new Promise((r) => canvas.toBlob(r, "image/jpeg", 0.85));
      return blob ? URL.createObjectURL(blob) : null;
    });
  }

  function toBase64Url(str) {
    const bytes = new TextEncoder().encode(str);
    let bin = "";
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  async function ensureProxyOrigin() {
    if (state.proxyOrigin) return state.proxyOrigin;
    state.proxyOrigin = await invoke("get_proxy_origin");
    return state.proxyOrigin;
  }

  function isHeifBytes(u8) {
    if (u8.length < 12) return false;
    return u8[4] === 0x66 && u8[5] === 0x74 && u8[6] === 0x79 && u8[7] === 0x70;
  }

  function detectMime(u8) {
    if (u8.length >= 3 && u8[0] === 0xff && u8[1] === 0xd8 && u8[2] === 0xff) return "image/jpeg";
    if (u8.length >= 4 && u8[0] === 0x89 && u8[1] === 0x50 && u8[2] === 0x4e && u8[3] === 0x47) return "image/png";
    if (u8.length >= 12 && u8[0] === 0x52 && u8[1] === 0x49 && u8[8] === 0x57 && u8[9] === 0x45) return "image/webp";
    return "image/jpeg";
  }

  async function decodeHeicToUrl(u8) {
    if (workerReady) {
      try {
        return await decodeHeicViaWorker(u8);
      } catch {
        // 回落到主线程解码
      }
    }
    if (typeof window.libheif !== "function") return null;
    if (!heifDecoderInstance) {
      const mod = window.libheif();
      heifDecoderInstance = new mod.HeifDecoder();
    }
    const imgs = heifDecoderInstance.decode(u8);
    if (!imgs || !imgs.length) return null;
    const img = imgs[0];
    const w = img.get_width();
    const h = img.get_height();
    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const ctx = canvas.getContext("2d");
    const imageData = ctx.createImageData(w, h);
    await new Promise((resolve, reject) => {
      img.display(imageData, (res) => (res ? resolve(res) : reject(new Error("HEIC display failed"))));
    });
    ctx.putImageData(imageData, 0, 0);
    const blob = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.85));
    return blob ? URL.createObjectURL(blob) : null;
  }

  async function resolveCoverUrl(rawUrl) {
    if (!rawUrl || !rawUrl.startsWith("http")) return "";
    if (coverCache.has(rawUrl)) return coverCache.get(rawUrl);
    if (coverInflight.has(rawUrl)) return coverInflight.get(rawUrl);

    const task = (async () => {
      try {
        const origin = await ensureProxyOrigin();
        const resp = await fetch(`${origin}/cover?u=${toBase64Url(rawUrl)}`);
        if (!resp.ok) return "";
        const buf = await resp.arrayBuffer();
        const u8 = new Uint8Array(buf);
        let objUrl = "";
        if (isHeifBytes(u8)) {
          objUrl = (await decodeHeicToUrl(u8)) || "";
        } else {
          objUrl = URL.createObjectURL(new Blob([u8], { type: detectMime(u8) }));
        }
        if (objUrl) {
          if (coverCache.size > 300) {
            const firstKey = coverCache.keys().next().value;
            const oldUrl = coverCache.get(firstKey);
            if (oldUrl) URL.revokeObjectURL(oldUrl);
            coverCache.delete(firstKey);
          }
          coverCache.set(rawUrl, objUrl);
        }
        return objUrl;
      } catch {
        return "";
      } finally {
        coverInflight.delete(rawUrl);
      }
    })();
    coverInflight.set(rawUrl, task);
    return task;
  }

  function hydrateCovers(root) {
    const imgs = root.querySelectorAll("img[data-cover]");
    imgs.forEach((img) => {
      const raw = img.getAttribute("data-cover");
      if (!raw) return;
      img.removeAttribute("data-cover");
      if (coverCache.has(raw)) {
        img.src = coverCache.get(raw);
        img.classList.add("loaded");
        return;
      }
      resolveCoverUrl(raw).then((url) => {
        if (url) {
          img.src = url;
          img.classList.add("loaded");
        }
      });
    });
  }

  function renderSkeletonGrid(container, count = 12) {
    container.innerHTML = Array.from({ length: count }, () => `
      <div class="skeleton-card">
        <div class="skeleton-cover"></div>
        <div class="skeleton-line"></div>
        <div class="skeleton-line short"></div>
      </div>`).join("");
  }

  // ---- 持久化曝光去重（避免每次重启从同一部剧开始，并透传 filter_ids 给服务端） ----
  const seenHistoryList = (() => {
    try {
      const arr = JSON.parse(localStorage.getItem("hg:seen-ids") || "[]");
      return Array.isArray(arr) ? arr.map(String) : [];
    } catch {
      return [];
    }
  })();
  const seenHistorySet = new Set(seenHistoryList);

  // 持久化「不感兴趣」过滤库（剧集 ID + 屏蔽分类标签）
  const dislikedTagsSet = new Set((() => {
    try {
      const arr = JSON.parse(localStorage.getItem("hg:disliked-tags") || "[]");
      return Array.isArray(arr) ? arr.map(String) : [];
    } catch {
      return [];
    }
  })());

  function addDislikedTag(tag) {
    if (!tag) return;
    dislikedTagsSet.add(String(tag));
    try {
      localStorage.setItem("hg:disliked-tags", JSON.stringify(Array.from(dislikedTagsSet).slice(-50)));
    } catch {}
  }

  function markSeriesSeen(seriesId) {
    if (!seriesId || seenHistorySet.has(seriesId)) return;
    seenHistorySet.add(seriesId);
    seenHistoryList.push(seriesId);
    while (seenHistoryList.length > 400) {
      const old = seenHistoryList.shift();
      seenHistorySet.delete(old);
    }
    try {
      localStorage.setItem("hg:seen-ids", JSON.stringify(seenHistoryList));
    } catch {}
  }

  function recentFilterIds() {
    return seenHistoryList.slice(-80);
  }

  // ---- 账号登录与状态管理（扫码 + 短信验证码 + 上行短信 MFA 自动轮询） ----
  let qrPollTimer = null;
  let mfaPollTimer = null;
  let smsCountdownTimer = null;

  function renderAccountStatus(acc) {
    const loggedIn = Boolean(acc && acc.loggedIn);
    $("btn-open-login").hidden = loggedIn;
    $("btn-logout").hidden = !loggedIn;
    if (loggedIn) {
      $("acct-name").textContent = acc.name || "红果用户";
      $("acct-desc").textContent = `UID: ${acc.userId || "-"} · 已启用官方个性化推荐与云端同步`;
      $("acct-desc").classList.add("online");
      if (acc.avatarUrl) {
        resolveCoverUrl(acc.avatarUrl).then((u) => {
          if (u) {
            $("acct-avatar").src = u;
            $("acct-avatar").hidden = false;
            $("acct-avatar-fallback").hidden = true;
          }
        });
      }
    } else {
      $("acct-name").textContent = "未登录红果账号";
      $("acct-desc").textContent = "登录后启用官方千人千面推荐算法与云端点赞/收藏同步";
      $("acct-desc").classList.remove("online");
      $("acct-avatar").hidden = true;
      $("acct-avatar-fallback").hidden = false;
    }
  }

  async function refreshAccountStatus() {
    try {
      const st = await invoke("get_account_status");
      renderAccountStatus(st);
    } catch {}
  }

  function stopQrPoll() {
    clearInterval(qrPollTimer);
    qrPollTimer = null;
  }

  function stopMfaPoll() {
    clearInterval(mfaPollTimer);
    mfaPollTimer = null;
  }

  function closeLoginModal() {
    stopQrPoll();
    stopMfaPoll();
    $("login-modal").hidden = true;
  }

  function onAccountChanged(acc, msg) {
    renderAccountStatus(acc);
    closeLoginModal();
    // 切换账号状态后清空推荐/榜单前端缓存，下次切回推荐直接拉账号专属流
    pageCache.discover.clear();
    pageCache.rank.clear();
    state.discover.items = [];
    toast(msg);
  }

  let qrIndexUrl = "";

  async function jumpToHongguoAuth() {
    if (!qrIndexUrl) {
      toast("请等待二维码生成完成");
      return;
    }
    haptic("light");
    const encoded = encodeURIComponent(qrIndexUrl);
    // 依次通过 iOS canOpenURL 精准探测本机「红果免费短剧」Scheme，绝不误跳番茄小说
    const candidates = [
      `dragonplaylet://webview?url=${encoded}`,
      `hongguoduanju://webview?url=${encoded}`,
      `hongguo://webview?url=${encoded}`,
      `phoenix://webview?url=${encoded}`,
      `snssdk513755://webview?url=${encoded}`,
      `snssdk8662://webview?url=${encoded}`,
      `dragonplaylet://`,
      `hongguoduanju://`,
    ];
    for (const u of candidates) {
      try {
        const ok = await invoke("open_external_url", { url: u });
        if (ok) {
          toast("已跳转「红果免费短剧」，请确认登录");
          return;
        }
      } catch {}
    }
    // 若未检测到红果短剧独立 Scheme，自动复制授权链接并提示（避免跳进番茄小说）
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(qrIndexUrl);
      }
    } catch {}
    toast("未检测到红果直连协议，请改用「手机号验证码」登录或用另一设备扫码");
  }

  async function startQrFlow() {
    stopQrPoll();
    qrIndexUrl = "";
    $("qr-img").hidden = true;
    $("qr-placeholder").hidden = false;
    $("qr-placeholder").textContent = "正在生成二维码...";
    $("btn-jump-qr-app").hidden = true;
    $("qr-status-text").textContent = "长按二维码或点下方按钮直接跳转「红果免费短剧」授权登录";
    try {
      const startRes = await invoke("qr_login_start");
      const dataUrl = typeof startRes === "string" ? startRes : (startRes && startRes.qrcode) || "";
      qrIndexUrl = typeof startRes === "object" && startRes ? (startRes.indexUrl || "") : "";
      $("qr-img").src = dataUrl;
      $("qr-img").hidden = false;
      $("qr-placeholder").hidden = true;
      $("btn-jump-qr-app").hidden = !qrIndexUrl;
      qrPollTimer = setInterval(async () => {
        if ($("login-modal").hidden) { stopQrPoll(); return; }
        try {
          const res = await invoke("qr_login_poll");
          if (res.status === "scanned") {
            $("qr-status-text").textContent = "已扫码，请在手机上点击确认登录";
          } else if (res.status === "rotated" && res.qrcode) {
            $("qr-img").src = res.qrcode;
            if (res.indexUrl) qrIndexUrl = res.indexUrl;
            $("btn-jump-qr-app").hidden = !qrIndexUrl;
            $("qr-status-text").textContent = "二维码已自动刷新，请重新长按或扫码";
          } else if (res.status === "expired" || res.status === "cancelled") {
            stopQrPoll();
            $("qr-status-text").textContent = res.status === "cancelled" ? "已取消，请点击刷新重试" : "二维码已过期，请点击刷新";
          } else if (res.status === "confirmed" && res.account) {
            onAccountChanged(res.account, `登录成功：${res.account.name || "红果用户"}，已切换官方个性化推荐`);
          }
        } catch {}
      }, 2000);
    } catch (err) {
      $("qr-placeholder").textContent = "生成失败";
      $("qr-status-text").textContent = String(err);
    }
  }

  $("btn-jump-qr-app").addEventListener("click", jumpToHongguoAuth);

  // 长按二维码 380ms 直接跳转官方红果 App 授权登录（免截图扫码）
  (() => {
    const qrBox = $("qr-box");
    if (!qrBox) return;
    let t = null;
    const clear = () => { clearTimeout(t); t = null; };
    qrBox.addEventListener("pointerdown", () => {
      if (!qrIndexUrl) return;
      clear();
      t = setTimeout(() => {
        t = null;
        jumpToHongguoAuth();
      }, 380);
    });
    qrBox.addEventListener("pointerup", clear);
    qrBox.addEventListener("pointercancel", clear);
    qrBox.addEventListener("pointerleave", clear);
    qrBox.addEventListener("contextmenu", (e) => {
      if (!qrIndexUrl) return;
      e.preventDefault();
      jumpToHongguoAuth();
    });
  })();

  $("btn-open-login").addEventListener("click", () => {
    $("login-modal").hidden = false;
    $("login-pane-qr").hidden = false;
    $("login-pane-sms").hidden = true;
    $("login-mode-tabs").querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c.dataset.lmode === "qr"));
    startQrFlow();
  });

  $("btn-close-login").addEventListener("click", closeLoginModal);
  $("btn-refresh-qr").addEventListener("click", startQrFlow);

  $("login-mode-tabs").addEventListener("click", (e) => {
    const btn = e.target.closest(".chip");
    if (!btn) return;
    const mode = btn.dataset.lmode;
    $("login-mode-tabs").querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c === btn));
    $("login-pane-qr").hidden = mode !== "qr";
    $("login-pane-sms").hidden = mode !== "sms";
    if (mode === "qr") startQrFlow();
    else stopQrPoll();
  });

  $("btn-send-sms").addEventListener("click", async () => {
    const mobile = $("sms-mobile").value.trim();
    if (!/^1\d{10}$/.test(mobile)) {
      toast("请输入 11 位中国大陆手机号");
      return;
    }
    const btn = $("btn-send-sms");
    btn.disabled = true;
    try {
      const msg = await invoke("sms_send_code", { mobile });
      $("sms-status-text").textContent = msg || "验证码已发送，请查收短信";
      let sec = 60;
      clearInterval(smsCountdownTimer);
      btn.textContent = `${sec}s`;
      smsCountdownTimer = setInterval(() => {
        sec--;
        if (sec <= 0) {
          clearInterval(smsCountdownTimer);
          btn.disabled = false;
          btn.textContent = "获取验证码";
        } else {
          btn.textContent = `${sec}s`;
        }
      }, 1000);
    } catch (err) {
      btn.disabled = false;
      $("sms-status-text").textContent = String(err);
      toast(String(err));
    }
  });

  $("login-pane-sms").addEventListener("submit", async (e) => {
    e.preventDefault();
    const mobile = $("sms-mobile").value.trim();
    const code = $("sms-code").value.trim();
    if (!/^1\d{10}$/.test(mobile) || code.length < 4) {
      toast("请输入正确的手机号和验证码");
      return;
    }
    const btn = $("btn-sms-submit");
    btn.disabled = true;
    btn.textContent = "登录中...";
    try {
      const res = await invoke("sms_login", { mobile, code });
      if (res.kind === "success" && res.account) {
        onAccountChanged(res.account, `登录成功：${res.account.name || "红果用户"}，已切换官方个性化推荐`);
      } else if (res.kind === "mfa") {
        const ch = res.channelMobile || "10691859839103";
        const sc = res.smsContent || "YZ";
        $("sms-status-text").innerHTML =
          `安全验证：请用本机发送短信 <strong style="color:#facc15">${esc(sc)}</strong> 到 <strong style="color:#facc15">${esc(ch)}</strong>，发送后将自动完成登录…`;
        stopMfaPoll();
        mfaPollTimer = setInterval(async () => {
          if ($("login-modal").hidden) { stopMfaPoll(); return; }
          try {
            const p = await invoke("sms_mfa_poll");
            if (p.kind === "success" && p.account) {
              stopMfaPoll();
              onAccountChanged(p.account, `验证通过，已登录：${p.account.name || "红果用户"}`);
            }
          } catch (e) {
            stopMfaPoll();
            $("sms-status-text").textContent = String(e);
          }
        }, 3000);
      }
    } catch (err) {
      $("sms-status-text").textContent = String(err);
      toast(String(err));
    } finally {
      btn.disabled = false;
      btn.textContent = "登录";
    }
  });

  $("btn-logout").addEventListener("click", async () => {
    try {
      const st = await invoke("logout_account");
      onAccountChanged(st, "已退出登录");
    } catch (err) {
      toast("退出失败: " + err);
    }
  });

  // 原生手机触感震动（iOS Taptic Engine / Android Vibrate）
  function haptic(style = "light") {
    try {
      invoke("trigger_haptic", { style }).catch(() => {});
    } catch {}
    try {
      if (navigator && typeof navigator.vibrate === "function") {
        navigator.vibrate(style === "medium" ? 16 : 8);
      }
    } catch {}
  }

  function popRailBtn(el) {
    if (!el) return;
    el.classList.remove("popping");
    void el.offsetWidth;
    el.classList.add("popping");
  }

  function spawnDoubleTapHeart(x, y) {
    const el = document.createElement("div");
    el.className = "double-tap-heart";
    el.style.left = `${x}px`;
    el.style.top = `${y}px`;
    const rot = (Math.random() * 26 - 13).toFixed(1);
    el.style.setProperty("--rot", `${rot}deg`);
    el.innerHTML = `<svg viewBox="0 0 24 24" fill="currentColor" width="100%" height="100%"><path d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>`;
    document.body.appendChild(el);
    el.addEventListener("animationend", () => el.remove(), { once: true });
    setTimeout(() => el.remove(), 800);
  }

  // ---- 导航切换（带原版上下弹动动画 + 轻震感） ----
  document.querySelectorAll(".nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      haptic("light");
      btn.classList.remove("bouncing");
      void btn.offsetWidth;
      btn.classList.add("bouncing");
      switchTab(btn.dataset.tab);
    });
  });

  function switchTab(tab) {
    const prev = state.tab;
    state.tab = tab;
    document.querySelectorAll(".nav-btn").forEach((b) => b.classList.toggle("active", b.dataset.tab === tab));
    document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + tab));
    const mainView = document.querySelector(".main-view");
    if (mainView) mainView.classList.toggle("feed-mode", tab === "discover");
    const appShell = $("app");
    if (appShell) appShell.classList.toggle("light-nav", tab !== "discover");

    if (prev === "discover" && tab !== "discover") {
      feedVideo.pause();
    } else if (tab === "discover") {
      if (state.discover.items.length === 0) {
        loadDiscover(true);
      } else if (!state.player.open && feedVideo.src) {
        feedVideo.play().catch(() => {});
      }
    }
    if (tab === "browse") {
      refreshTheaterResume();
      if (state.browse.items.length === 0) loadBrowse(true);
    }
    if (tab === "rank" && state.rank.items.length === 0) loadRank(true);
    if (tab === "library") loadLibrary();
  }

  // ---- 通用卡片渲染 ----
  function renderCardGrid(container, items, onOpen) {
    if (!items.length) {
      container.innerHTML = `<div class="empty-tip">暂无数据</div>`;
      return;
    }
    container.innerHTML = items.map((it, idx) => {
      const badge = it.badge || it.seasonTag || "";
      const epText = it.episode ? `看到第${it.episode}集` : (it.episodeCnt ? `全${it.episodeCnt}集` : "");
      const sub = it.heatText || it.subTitle || (it.tags && it.tags.slice(0, 2).join(" · ")) || "";
      return `
        <article class="drama-card" data-idx="${idx}">
          <div class="cover-wrap">
            <img data-cover="${esc(it.cover)}" alt="" />
            ${badge ? `<span class="cover-badge">${esc(badge)}</span>` : ""}
            ${epText ? `<span class="cover-ep">${esc(epText)}</span>` : ""}
          </div>
          <div class="card-meta">
            <div class="card-title">${esc(it.title)}</div>
            <div class="card-sub">${esc(sub)}</div>
          </div>
        </article>`;
    }).join("");
    container.querySelectorAll(".drama-card").forEach((el) => {
      el.addEventListener("click", () => onOpen(items[Number(el.dataset.idx)]));
    });
    hydrateCovers(container);
  }

  // ---- 抖音式推荐流 ----
  const feedStage = $("feed-stage");
  const feedTrack = $("feed-track");
  const feedBg = $("feed-bg");
  const feedPoster = $("feed-poster");
  const feedVideo = $("feed-video");
  const feedDanmakuLayer = $("feed-danmaku-layer");
  const feedStatus = $("feed-status");
  let feedLoadTimer = null;
  let feedAnimating = false;
  let feedAnimTimer = null;
  const feedPlayIndicator = $("feed-play-indicator");
  const feedProgressFill = $("feed-progress-fill");
  const feedTime = $("feed-time");
  const feedBtnPlay = $("feed-btn-play");
  const feedBtnMute = $("feed-btn-mute");
  const feedBtnDanmaku = $("feed-btn-danmaku");

  function syncFeedLabels(actualDef) {
    const qVal = state.discover.quality;
    $("feed-quality-label").textContent = qVal ? `${qVal}P` : (actualDef ? `${actualDef}P` : "智能");
    const rateTxt = state.discover.rate === 1 ? "倍速" : `${state.discover.rate}x`;
    $("feed-rate-label").textContent = rateTxt;
    const topRateLbl = $("feed-top-rate-label");
    if (topRateLbl) topRateLbl.textContent = rateTxt;
    feedBtnDanmaku.classList.toggle("active", state.discover.danmakuEnabled);
    const mobileDm = $("feed-btn-mobile-danmaku");
    if (mobileDm) mobileDm.classList.toggle("active", state.discover.danmakuEnabled);
  }

  function clearDanmaku() {
    state.discover.danmakuItems = [];
    state.discover.danmakuCursor = 0;
    feedDanmakuLayer.innerHTML = "";
  }

  function emitDanmakuAt(ms) {
    if (!state.discover.danmakuEnabled || !state.discover.danmakuItems.length) return;
    const list = state.discover.danmakuItems;
    let emitted = 0;
    while (state.discover.danmakuCursor < list.length) {
      const dm = list[state.discover.danmakuCursor];
      if (dm.offsetMs > ms + 350) break;
      state.discover.danmakuCursor++;
      if (ms - dm.offsetMs > 1500) continue;
      if (emitted >= 3) continue;
      emitted++;
      const el = document.createElement("span");
      el.className = "dm-item";
      el.textContent = dm.text;
      const lane = state.discover.danmakuLane++ % 6;
      el.style.top = `${10 + lane * 32}px`;
      el.addEventListener("animationend", () => el.remove(), { once: true });
      feedDanmakuLayer.appendChild(el);
    }
  }

  $("feed-sel-rate").value = String(state.discover.rate);
  $("feed-sel-quality").value = state.discover.quality;
  syncFeedLabels(0);
  document.querySelector(".main-view")?.classList.add("feed-mode");

  function fmtSec(sec) {
    if (!Number.isFinite(sec) || sec < 0) return "00:00";
    const m = Math.floor(sec / 60);
    const s = Math.floor(sec % 60);
    return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }

  function fmtCount(n, fallback) {
    const v = Number(n || 0);
    if (v <= 0) return fallback;
    if (v >= 10000) return `${(v / 10000).toFixed(1)}万`;
    return String(v);
  }

  function fmtTimeAgo(ms) {
    if (!ms) return "";
    const diff = Math.max(0, Date.now() - ms);
    const min = Math.floor(diff / 60000);
    if (min < 1) return "刚刚";
    if (min < 60) return `${min}分钟前`;
    const hr = Math.floor(min / 60);
    if (hr < 24) return `${hr}小时前`;
    const d = Math.floor(hr / 24);
    if (d < 30) return `${d}天前`;
    const dt = new Date(ms);
    return `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, "0")}-${String(dt.getDate()).padStart(2, "0")}`;
  }

  function refreshFeedStatsUI() {
    const it = state.discover.items[state.discover.currentIdx];
    const sid = it ? it.seriesId : "";
    const vid = (it && it.vid) || state.discover.stats.vid || "";
    const liked = Boolean(vid && state.discover.likeSet.has(vid));
    const faved = Boolean(sid && state.discover.favSet.has(sid));

    const baseDigg = state.discover.stats.seriesId === sid ? state.discover.stats.digg : 0;
    const baseComment = state.discover.stats.seriesId === sid ? state.discover.stats.comment : (it ? it.commentCount || 0 : 0);
    const baseFollow = state.discover.stats.seriesId === sid ? state.discover.stats.follow : 0;

    $("feed-btn-like").classList.toggle("like-active", liked);
    $("feed-like-count").textContent = fmtCount(baseDigg + (liked ? 1 : 0), "点赞");
    $("feed-comment-count").textContent = fmtCount(baseComment, "评论");
    $("feed-btn-fav").classList.toggle("fav-active", faved);
    $("feed-fav-count").textContent = fmtCount(baseFollow + (faved ? 1 : 0), faved ? "已收藏" : "收藏");
  }

  function refreshFeedFavBtn() {
    refreshFeedStatsUI();
  }

  function closeCommentDrawer() {
    state.comments.open = false;
    $("comment-drawer").hidden = true;
  }

  async function openCommentDrawer() {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    state.comments.open = true;
    state.comments.seriesId = it.seriesId;
    state.comments.vid = it.vid || state.discover.stats.vid || "";
    $("comment-drawer").hidden = false;
    loadComments(true);
  }

  async function loadComments(reset) {
    if (state.comments.loading) return;
    const listEl = $("comment-list");
    const sumEl = $("comment-summary");
    state.comments.loading = true;
    if (reset) {
      state.comments.items = [];
      state.comments.cursor = "";
      state.comments.hasMore = false;
      $("btn-more-comments").hidden = true;
      sumEl.hidden = true;
      listEl.innerHTML = `<div class="empty-tip">正在加载评论...</div>`;
    }
    try {
      let page;
      if (state.comments.mode === "episode" && state.comments.vid) {
        page = await invoke("get_episode_comments", {
          vid: state.comments.vid,
          seriesId: state.comments.seriesId,
          cursor: state.comments.cursor,
        });
        if (reset && page.total > 0) {
          state.discover.stats.comment = Math.max(state.discover.stats.comment, page.total);
          refreshFeedStatsUI();
        }
        const cTitle = $("comment-drawer-title");
        if (cTitle) {
          const totalC = page.total || state.discover.stats.comment || 0;
          cTitle.textContent = totalC > 0 ? `${totalC}条评论` : "评论";
        }
      } else {
        const rev = await invoke("get_series_reviews", {
          seriesId: state.comments.seriesId,
          cursor: state.comments.cursor,
        });
        page = rev;
        const cTitle = $("comment-drawer-title");
        if (cTitle) {
          const totalR = rev.total || 0;
          cTitle.textContent = totalR > 0 ? `${totalR}条剧评` : "剧评";
        }
        if (rev.score) {
          sumEl.textContent = `红果评分 ${rev.score} 分 · ${fmtCount(rev.scoreCnt, "0")} 人点评`;
          sumEl.hidden = false;
        }
      }
      const incoming = page.items || [];
      state.comments.items = reset ? incoming : state.comments.items.concat(incoming);
      state.comments.cursor = page.nextCursor || "";
      state.comments.hasMore = Boolean(page.hasMore && state.comments.cursor);

      if (!state.comments.items.length) {
        listEl.innerHTML = `<div class="empty-tip">暂无评论</div>`;
      } else {
        listEl.innerHTML = state.comments.items.map((c, idx) => `
          <div class="comment-item" data-cidx="${idx}">
            <img class="comment-avatar" data-cover="${esc(c.avatar || "")}" alt="" />
            <div class="comment-body">
              <div class="comment-user">
                <span>${esc(c.userName || "观众")}</span>
                ${c.score ? `<span>${esc(c.score)}分</span>` : ""}
              </div>
              <div class="comment-text">${esc(c.text)}</div>
              <div class="comment-meta">
                <span>${fmtTimeAgo(c.createTime)}</span>
                <span>回复</span>
              </div>
              ${c.replyCount ? `<button type="button" class="reply-toggle-btn" data-cid="${esc(c.commentId || "")}" data-rcnt="${c.replyCount}">展开${c.replyCount}条回复 ⌄</button><div class="reply-box" hidden></div>` : ""}
            </div>
            <div class="cmt-right-like">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><path d="M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54L12 21.35z"/></svg>
              <span>${fmtCount(c.diggCount, "")}</span>
            </div>
          </div>`).join("");
        hydrateCovers(listEl);

        listEl.querySelectorAll(".reply-toggle-btn").forEach((btn) => {
          btn.addEventListener("click", () => toggleCommentReplies(btn));
        });
      }
      $("btn-more-comments").hidden = !state.comments.hasMore;
    } catch (err) {
      if (reset) listEl.innerHTML = `<div class="empty-tip">加载评论失败：${esc(err)}</div>`;
    } finally {
      state.comments.loading = false;
    }
  }

  async function loadRepliesIntoBox(box, btn, commentId, reset) {
    if (box.dataset.loading === "1") return;
    box.dataset.loading = "1";
    const totalCnt = Number(btn.dataset.rcnt || 0);
    if (reset) {
      box.dataset.cursor = "";
      box._items = [];
      box.innerHTML = `<div class="reply-meta">正在加载回复...</div>`;
    }
    try {
      const page = await invoke("get_comment_replies", {
        mode: state.comments.mode,
        vid: state.comments.vid || "",
        seriesId: state.comments.seriesId,
        commentId,
        cursor: box.dataset.cursor || "",
      });
      const incoming = (page && page.items) || [];
      box._items = reset ? incoming : (box._items || []).concat(incoming);
      box.dataset.cursor = (page && page.nextCursor) || "";
      const hasMore = Boolean(page && page.hasMore && box.dataset.cursor);

      if (!box._items.length) {
        box.innerHTML = `<div class="reply-meta">暂无可展示的回复</div>`;
      } else {
        const rows = box._items.map((r) => `
          <div class="reply-item">
            <img class="reply-avatar" data-cover="${esc(r.avatar || "")}" alt="" />
            <div class="reply-body">
              <div class="reply-user">
                <span>${esc(r.userName || "观众")}</span>
                ${r.replyToName ? ` <span class="reply-to">回复 @${esc(r.replyToName)}</span>` : ""}
              </div>
              <div class="reply-text">${esc(r.text)}</div>
              <div class="reply-meta">
                <span>${fmtTimeAgo(r.createTime)}</span>
                <span>♥ ${fmtCount(r.diggCount, "0")}</span>
              </div>
            </div>
          </div>`).join("");
        const moreBtn = hasMore ? `<button type="button" class="reply-more-btn">展开更多回复 ▾</button>` : "";
        const collapseBtn = `<button type="button" class="reply-collapse-btn">收起 ▴</button>`;
        box.innerHTML = `${rows}<div class="reply-actions">${moreBtn}${collapseBtn}</div>`;
        hydrateCovers(box);
        const mBtn = box.querySelector(".reply-more-btn");
        if (mBtn) mBtn.addEventListener("click", () => loadRepliesIntoBox(box, btn, commentId, false));
        const cBtn = box.querySelector(".reply-collapse-btn");
        if (cBtn) {
          cBtn.addEventListener("click", () => {
            box.hidden = true;
            btn.textContent = `展开 ${totalCnt} 条回复 ▾`;
          });
        }
      }
      btn.textContent = `收起回复 ▴`;
    } catch (err) {
      if (reset) box.innerHTML = `<div class="reply-meta">加载回复失败：${esc(err)}</div>`;
    } finally {
      box.dataset.loading = "0";
    }
  }

  function toggleCommentReplies(btn) {
    const item = btn.closest(".comment-item");
    const box = item && item.querySelector(".reply-box");
    const cid = btn.dataset.cid;
    const totalCnt = Number(btn.dataset.rcnt || 0);
    if (!box || !cid) return;
    if (!box.hidden) {
      box.hidden = true;
      btn.textContent = `展开 ${totalCnt} 条回复 ▾`;
      return;
    }
    box.hidden = false;
    if (box._items && box._items.length > 0) {
      btn.textContent = `收起回复 ▴`;
      return;
    }
    loadRepliesIntoBox(box, btn, cid, true);
  }

  let suppressNextVideoClick = false;
  let lastVideoTapAt = 0;
  let singleTapTimer = null;

  function toggleFeedPlay() {
    if (suppressNextVideoClick) {
      suppressNextVideoClick = false;
      return;
    }
    if (!feedVideo.src) return;
    if (feedVideo.paused) {
      feedVideo.play().catch(() => {});
    } else {
      feedVideo.pause();
    }
  }

  function handleFeedVideoTap(e) {
    if (suppressNextVideoClick) {
      suppressNextVideoClick = false;
      return;
    }
    const now = performance.now();
    if (now - lastVideoTapAt < 260) {
      // 双击屏幕红心点赞 + 中等震感
      lastVideoTapAt = 0;
      clearTimeout(singleTapTimer);
      singleTapTimer = null;
      spawnDoubleTapHeart(e.clientX || window.innerWidth / 2, e.clientY || window.innerHeight / 2);
      haptic("medium");
      const it = state.discover.items[state.discover.currentIdx];
      const vid = (it && it.vid) || state.discover.stats.vid;
      if (vid && !state.discover.likeSet.has(vid)) {
        state.discover.likeSet.add(vid);
        try {
          localStorage.setItem("hg:likes", JSON.stringify(Array.from(state.discover.likeSet).slice(-300)));
        } catch {}
        refreshFeedStatsUI();
        popRailBtn($("feed-btn-like"));
        if (it && it.seriesId) {
          invoke("sync_like", { vid, seriesId: it.seriesId, digg: true }).catch(() => {});
        }
      }
      return;
    }
    lastVideoTapAt = now;
    clearTimeout(singleTapTimer);
    singleTapTimer = setTimeout(() => {
      singleTapTimer = null;
      toggleFeedPlay();
    }, 220);
  }

  feedVideo.addEventListener("click", handleFeedVideoTap);
  feedBtnPlay.addEventListener("click", toggleFeedPlay);
  feedVideo.addEventListener("play", () => {
    feedBtnPlay.textContent = "❚❚";
    feedPlayIndicator.hidden = true;
  });
  feedVideo.addEventListener("playing", () => {
    feedPoster.hidden = true;
    feedStatus.hidden = true;
  });
  feedVideo.addEventListener("pause", () => {
    feedBtnPlay.textContent = "▶";
    if (feedVideo.src && feedPoster.hidden) feedPlayIndicator.hidden = false;
  });
  function bindSeekBar(wrapEl, video, fillEl, timeEl, toastEl) {
    if (!wrapEl || !video) return;
    let activePointerId = null;
    let previewRatio = 0;

    const calcRatio = (clientX) => {
      const rect = wrapEl.getBoundingClientRect();
      if (rect.width <= 0) return 0;
      return Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    };

    const updatePreview = (ratio) => {
      previewRatio = ratio;
      fillEl.style.width = `${(ratio * 100).toFixed(2)}%`;
      const dur = Number.isFinite(video.duration) && video.duration > 0 ? video.duration : 0;
      const target = dur * ratio;
      if (timeEl) timeEl.textContent = `${fmtSec(target)} / ${fmtSec(dur)}`;
      if (toastEl && dur > 0) {
        toastEl.textContent = `${fmtSec(target)} / ${fmtSec(dur)}`;
        toastEl.hidden = false;
      }
    };

    wrapEl.addEventListener("pointerdown", (e) => {
      if (e.button !== undefined && e.button !== 0 && e.pointerType === "mouse") return;
      e.stopPropagation();
      e.preventDefault();
      activePointerId = e.pointerId;
      wrapEl.dataset.dragging = "1";
      wrapEl.classList.add("dragging");
      try { wrapEl.setPointerCapture(e.pointerId); } catch {}
      updatePreview(calcRatio(e.clientX));
    });

    wrapEl.addEventListener("pointermove", (e) => {
      if (activePointerId === null || e.pointerId !== activePointerId) return;
      e.stopPropagation();
      e.preventDefault();
      updatePreview(calcRatio(e.clientX));
    });

    const finishSeek = (e) => {
      if (activePointerId === null || e.pointerId !== activePointerId) return;
      e.stopPropagation();
      activePointerId = null;
      delete wrapEl.dataset.dragging;
      wrapEl.classList.remove("dragging");
      if (toastEl) toastEl.hidden = true;
      try { wrapEl.releasePointerCapture(e.pointerId); } catch {}
      const dur = Number.isFinite(video.duration) && video.duration > 0 ? video.duration : 0;
      if (dur > 0) {
        video.currentTime = dur * previewRatio;
      }
    };

    wrapEl.addEventListener("pointerup", finishSeek);
    wrapEl.addEventListener("pointercancel", finishSeek);
  }

  const feedProgressWrap = $("feed-progress-wrap");
  const feedSeekToast = $("feed-seek-toast");

  feedVideo.addEventListener("loadedmetadata", () => {
    const isLandscape = feedVideo.videoWidth > 0 && feedVideo.videoHeight > 0 && feedVideo.videoWidth > feedVideo.videoHeight;
    feedVideo.classList.toggle("landscape", isLandscape);
  });

  feedVideo.addEventListener("timeupdate", () => {
    const cur = feedVideo.currentTime || 0;
    const dur = feedVideo.duration || 0;
    if (feedProgressWrap.dataset.dragging !== "1") {
      feedTime.textContent = `${fmtSec(cur)} / ${fmtSec(dur)}`;
      feedProgressFill.style.width = dur > 0 ? `${Math.min(100, (cur / dur) * 100)}%` : "0%";
    }
    emitDanmakuAt(Math.floor(cur * 1000));
  });
  feedVideo.addEventListener("seeked", () => {
    const ms = Math.floor((feedVideo.currentTime || 0) * 1000);
    const idx = state.discover.danmakuItems.findIndex((d) => d.offsetMs >= ms);
    state.discover.danmakuCursor = idx >= 0 ? idx : state.discover.danmakuItems.length;
    feedDanmakuLayer.innerHTML = "";
  });
  feedVideo.addEventListener("ended", () => {
    if (state.discover.autoNext) {
      playNextEpisodeInFeed();
    }
  });

  bindSeekBar(feedProgressWrap, feedVideo, feedProgressFill, feedTime, feedSeekToast);

  function toggleDanmaku() {
    state.discover.danmakuEnabled = !state.discover.danmakuEnabled;
    localStorage.setItem("hg:danmaku", state.discover.danmakuEnabled ? "1" : "0");
    syncFeedLabels(0);
    if (!state.discover.danmakuEnabled) feedDanmakuLayer.innerHTML = "";
    toast(state.discover.danmakuEnabled ? "已开启弹幕" : "已关闭弹幕");
  }

  feedBtnDanmaku.addEventListener("click", toggleDanmaku);
  const mobileDmBtn = $("feed-btn-mobile-danmaku");
  if (mobileDmBtn) mobileDmBtn.addEventListener("click", (e) => { e.stopPropagation(); toggleDanmaku(); });

  const feedIntroExpand = $("feed-intro-expand");
  if (feedIntroExpand) {
    feedIntroExpand.addEventListener("click", (e) => {
      e.stopPropagation();
      const txt = $("feed-intro-text");
      const expanded = txt.classList.toggle("expanded");
      feedIntroExpand.textContent = expanded ? "收起" : "展开";
    });
  }

  const cmtInputBar = $("cmt-input-bar");
  if (cmtInputBar) {
    cmtInputBar.addEventListener("click", () => {
      toast("当前支持浏览评论与展开回复");
    });
  }
  $("feed-sel-rate").addEventListener("change", (e) => {
    state.discover.rate = Number(e.target.value) || 1;
    localStorage.setItem("hg:rate", String(state.discover.rate));
    feedVideo.playbackRate = state.discover.rate;
    syncFeedLabels(0);
  });
  $("feed-sel-quality").addEventListener("change", (e) => {
    state.discover.quality = e.target.value;
    localStorage.setItem("hg:quality", state.discover.quality);
    syncFeedLabels(0);
    const it = state.discover.items[state.discover.currentIdx];
    const eps = state.discover.currentDetail && state.discover.currentDetail.episodes;
    const ep = eps && eps[state.discover.currentEpIndex];
    if (it && ep) {
      playFeedEpisode(it, state.discover.currentDetail, state.discover.currentEpIndex, ep);
    } else {
      playFeedAt(state.discover.currentIdx, feedVideo.currentTime || 0);
    }
  });
  feedBtnMute.addEventListener("click", () => {
    feedVideo.muted = !feedVideo.muted;
    $("feed-icon-vol-on").hidden = feedVideo.muted;
    $("feed-icon-vol-off").hidden = !feedVideo.muted;
  });
  $("feed-btn-fullscreen").addEventListener("click", () => {
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    } else if (feedStage.requestFullscreen) {
      feedStage.requestFullscreen().catch(() => {});
    }
  });

  $("feed-btn-share").addEventListener("click", async () => {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    const text = `《${it.title}》（红果短剧 ID: ${it.seriesId}）`;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        toast("已复制剧集信息，可粘贴分享");
        return;
      }
    } catch {}
    toast(text);
  });

  $("feed-btn-like").addEventListener("click", () => {
    const it = state.discover.items[state.discover.currentIdx];
    const vid = (it && it.vid) || state.discover.stats.vid;
    if (!vid) return;
    haptic("medium");
    popRailBtn($("feed-btn-like"));
    let nowLiked = false;
    if (state.discover.likeSet.has(vid)) {
      state.discover.likeSet.delete(vid);
      nowLiked = false;
    } else {
      state.discover.likeSet.add(vid);
      nowLiked = true;
    }
    try {
      localStorage.setItem("hg:likes", JSON.stringify(Array.from(state.discover.likeSet).slice(-300)));
    } catch {}
    refreshFeedStatsUI();
    if (it && it.seriesId) {
      invoke("sync_like", { vid, seriesId: it.seriesId, digg: nowLiked }).catch(() => {});
    }
  });

  $("feed-btn-comment").addEventListener("click", () => {
    if (state.comments.open) closeCommentDrawer();
    else openCommentDrawer();
  });
  $("btn-close-comments").addEventListener("click", closeCommentDrawer);
  $("btn-more-comments").addEventListener("click", () => loadComments(false));
  $("comment-tabs").addEventListener("click", (e) => {
    const btn = e.target.closest(".chip");
    if (!btn) return;
    state.comments.mode = btn.dataset.cmode;
    $("comment-tabs").querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c === btn));
    loadComments(true);
  });

  $("feed-btn-fav").addEventListener("click", async () => {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    haptic("medium");
    popRailBtn($("feed-btn-fav"));
    try {
      const added = await invoke("toggle_favorite", {
        item: {
          seriesId: it.seriesId,
          title: it.title,
          cover: it.cover,
          totalEpisodes: it.episodeCnt || 0,
          addedAt: Date.now(),
        },
      });
      if (added) state.discover.favSet.add(it.seriesId);
      else state.discover.favSet.delete(it.seriesId);
      refreshFeedFavBtn();
      invoke("sync_collect", { seriesId: it.seriesId, collect: Boolean(added) }).catch(() => {});
      toast(added ? "已加入收藏" : "已取消收藏");
    } catch (err) {
      toast("收藏失败: " + err);
    }
  });

  function openCurrentFeedDetail() {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    feedVideo.pause();
    const curEpNum = (state.discover.currentDetail?.episodes?.[state.discover.currentEpIndex]?.vidIndex) || (state.discover.currentEpIndex + 1) || 1;
    openDramaDetail(it.seriesId, it.title, it.cover, curEpNum);
  }

  $("feed-btn-episodes").addEventListener("click", () => {
    if (window.innerWidth < 768) openEpisodeSheet();
    else openCurrentFeedPlayer();
  });
  const feedTitleRow = document.querySelector(".feed-title-row");
  if (feedTitleRow) feedTitleRow.addEventListener("click", openCurrentFeedDetail);
  const feedSubEl = $("feed-sub");
  if (feedSubEl) {
    feedSubEl.style.cursor = "pointer";
    feedSubEl.addEventListener("click", (e) => {
      e.stopPropagation();
      openEpisodeSheet();
    });
  }
  const mobileFullBar = $("feed-mobile-full-bar");
  if (mobileFullBar) mobileFullBar.addEventListener("click", openEpisodeSheet);

  function openCurrentFeedPlayer() {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    feedVideo.pause();
    const curEpNum = (state.discover.currentDetail?.episodes?.[state.discover.currentEpIndex]?.vidIndex) || (state.discover.currentEpIndex + 1) || 1;
    openSeries(it.seriesId, it.title, it.cover, curEpNum);
  }
  const mobileSearchBtn = $("feed-btn-mobile-search");
  if (mobileSearchBtn) {
    mobileSearchBtn.addEventListener("click", () => {
      switchTab("search");
      setTimeout(() => $("search-input")?.focus(), 100);
    });
  }

  // ---- 长按视频弹出纯白功能菜单（倍速 / 清晰度 / 不感兴趣 / 清屏 / 弹幕 / 定时关闭） ----
  const lpSheetMask = $("lp-sheet");
  let lpOpen = false;
  let lpCloseTimer = null;
  let sleepTimer = null;
  const sleepModes = [
    { label: "关闭", mins: 0 },
    { label: "15分钟", mins: 15 },
    { label: "30分钟", mins: 30 },
    { label: "60分钟", mins: 60 },
  ];
  let sleepIdx = 0;

  function syncLongPressUI() {
    $("lp-rate-seg").querySelectorAll("button").forEach((b) => {
      b.classList.toggle("active", Number(b.dataset.rate) === Number(state.discover.rate));
    });
    $("lp-quality-seg").querySelectorAll("button").forEach((b) => {
      b.classList.toggle("active", b.dataset.q === String(state.discover.quality || ""));
    });
    $("lp-sw-clean").classList.toggle("on", feedStage.classList.contains("clean-mode"));
    $("lp-sw-danmaku").classList.toggle("on", state.discover.danmakuEnabled);
    $("lp-sw-autonext").classList.toggle("on", state.discover.autoNext);
    $("lp-sleep-val").textContent = `${sleepModes[sleepIdx].label} ›`;
  }

  function openLongPressSheet() {
    if (state.tab !== "discover" || state.player.open || ddState.open || epSheetState.open) return;
    clearTimeout(lpCloseTimer);
    lpOpen = true;
    syncLongPressUI();
    lpSheetMask.hidden = false;
    requestAnimationFrame(() => lpSheetMask.classList.add("open"));
  }

  function closeLongPressSheet() {
    if (!lpOpen) return;
    lpOpen = false;
    lpSheetMask.classList.remove("open");
    clearTimeout(lpCloseTimer);
    lpCloseTimer = setTimeout(() => {
      if (!lpOpen) lpSheetMask.hidden = true;
    }, 260);
  }

  lpSheetMask.addEventListener("click", (e) => {
    if (e.target === lpSheetMask) closeLongPressSheet();
  });

  $("lp-rate-seg").addEventListener("click", (e) => {
    const btn = e.target.closest("button");
    if (!btn) return;
    state.discover.rate = Number(btn.dataset.rate) || 1;
    localStorage.setItem("hg:rate", String(state.discover.rate));
    $("feed-sel-rate").value = String(state.discover.rate);
    feedVideo.playbackRate = state.discover.rate;
    syncFeedLabels(0);
    syncLongPressUI();
    toast(`已切换 ${state.discover.rate}x 倍速`);
  });

  $("lp-quality-seg").addEventListener("click", (e) => {
    const btn = e.target.closest("button");
    if (!btn) return;
    state.discover.quality = btn.dataset.q;
    localStorage.setItem("hg:quality", state.discover.quality);
    $("feed-sel-quality").value = state.discover.quality;
    syncFeedLabels(0);
    syncLongPressUI();
    closeLongPressSheet();
    const it = state.discover.items[state.discover.currentIdx];
    const eps = state.discover.currentDetail && state.discover.currentDetail.episodes;
    const ep = eps && eps[state.discover.currentEpIndex];
    if (it && ep) {
      playFeedEpisode(it, state.discover.currentDetail, state.discover.currentEpIndex, ep);
    } else {
      playFeedAt(state.discover.currentIdx, feedVideo.currentTime || 0, true);
    }
    toast(state.discover.quality ? `正在切换 ${state.discover.quality}P` : "已切换智能画质");
  });

  // ---- 「为什么不喜欢该内容？」纯白反馈抽屉（多选屏蔽剧/分类/内容问题 + 真实过滤跳剧） ----
  const dlSheetMask = $("dislike-sheet");
  let dlOpen = false;
  let dlCloseTimer = null;

  function openDislikeSheet() {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    clearTimeout(dlCloseTimer);
    dlOpen = true;

    const coverEl = $("dl-cover");
    coverEl.removeAttribute("src");
    if (it.cover) {
      resolveCoverUrl(it.cover).then((u) => { if (u) coverEl.src = u; });
    }

    const baseTitle = extractBaseSeriesTitle(it.title || "");
    const kindTxt = Number(it.contentType) === 1004 ? "漫剧" : "真人剧";
    const cards = [
      { kind: "series", k: "这部剧", v: it.title || "", val: it.seriesId, active: true },
      { kind: "type", k: "视频类型", v: kindTxt, val: kindTxt, active: false },
      { kind: "base", k: "同系列", v: baseTitle || it.title || "", val: baseTitle || "", active: false },
    ];
    (it.tags || []).slice(0, 3).forEach((t) => {
      cards.push({ kind: "tag", k: "分类", v: t, val: t, active: false });
    });

    const grid = $("dl-reason-grid");
    grid.innerHTML = cards.map((c, idx) => `
      <button type="button" class="dl-chip ${c.active ? "active" : ""}" data-dkind="${c.kind}" data-dval="${esc(c.val)}" data-di="${idx}">
        <span class="dl-chip-k">${esc(c.k)}</span>
        <span class="dl-chip-v">${esc(c.v)}</span>
      </button>`).join("");

    grid.querySelectorAll(".dl-chip").forEach((b) => {
      b.addEventListener("click", () => b.classList.toggle("active"));
    });

    $("dl-issue-grid").querySelectorAll(".dl-chip").forEach((b) => b.classList.remove("active"));

    dlSheetMask.hidden = false;
    requestAnimationFrame(() => dlSheetMask.classList.add("open"));
  }

  function closeDislikeSheet() {
    if (!dlOpen) return;
    dlOpen = false;
    dlSheetMask.classList.remove("open");
    clearTimeout(dlCloseTimer);
    dlCloseTimer = setTimeout(() => {
      if (!dlOpen) dlSheetMask.hidden = true;
    }, 260);
  }

  $("btn-close-dislike").addEventListener("click", closeDislikeSheet);
  dlSheetMask.addEventListener("click", (e) => {
    if (e.target === dlSheetMask) closeDislikeSheet();
  });

  $("dl-issue-grid").addEventListener("click", (e) => {
    const btn = e.target.closest(".dl-chip");
    if (btn) btn.classList.toggle("active");
  });

  $("btn-submit-dislike").addEventListener("click", async () => {
    const it = state.discover.items[state.discover.currentIdx];
    const selectedReasons = Array.from($("dl-reason-grid").querySelectorAll(".dl-chip.active"));
    if (it && it.seriesId) {
      markSeriesSeen(it.seriesId);
    }
    for (const btn of selectedReasons) {
      if (btn.dataset.dkind === "tag" && btn.dataset.dval) {
        addDislikedTag(btn.dataset.dval);
      }
    }

    // 立即从当前推荐队列与快照中剔除本剧
    const curIdx = state.discover.currentIdx;
    if (it && state.discover.items[curIdx]?.seriesId === it.seriesId) {
      state.discover.items.splice(curIdx, 1);
      saveFeedSnapshot(state.discover.channel, state.discover.items);
    }

    closeDislikeSheet();
    state.discover.seriesLock = false;
    syncSeriesLockUI();
    toast("反馈成功，将减少此类视频推荐");

    if (state.discover.items.length <= curIdx) {
      await loadDiscover(false);
    }
    const nextIdx = Math.min(curIdx, Math.max(0, state.discover.items.length - 1));
    if (state.discover.items[nextIdx]) {
      playFeedAt(nextIdx, 0, true);
    } else {
      loadDiscover(true, true);
    }
  });

  $("lp-btn-dislike").addEventListener("click", () => {
    closeLongPressSheet();
    openDislikeSheet();
  });

  function setCleanMode(flag) {
    feedStage.classList.toggle("clean-mode", Boolean(flag));
    $("feed-btn-exit-clean").hidden = !flag;
    syncLongPressUI();
  }

  $("lp-btn-clean").addEventListener("click", () => {
    const next = !feedStage.classList.contains("clean-mode");
    setCleanMode(next);
    closeLongPressSheet();
  });

  $("feed-btn-exit-clean").addEventListener("click", (e) => {
    e.stopPropagation();
    setCleanMode(false);
  });

  $("lp-btn-danmaku").addEventListener("click", () => {
    toggleDanmaku();
    syncLongPressUI();
  });

  $("lp-btn-autonext").addEventListener("click", () => {
    state.discover.autoNext = !state.discover.autoNext;
    syncLongPressUI();
    toast(state.discover.autoNext ? "已开启自动连播" : "已关闭自动连播");
  });

  $("lp-btn-sleep").addEventListener("click", () => {
    sleepIdx = (sleepIdx + 1) % sleepModes.length;
    clearTimeout(sleepTimer);
    sleepTimer = null;
    const m = sleepModes[sleepIdx];
    if (m.mins > 0) {
      sleepTimer = setTimeout(() => {
        feedVideo.pause();
        videoEl.pause();
        sleepIdx = 0;
        syncLongPressUI();
        toast("定时关闭已生效，已自动暂停播放");
      }, m.mins * 60 * 1000);
      toast(`将在 ${m.label} 后自动暂停`);
    } else {
      toast("已关闭定时暂停");
    }
    syncLongPressUI();
  });

  $("lp-btn-detail").addEventListener("click", () => {
    closeLongPressSheet();
    openCurrentFeedDetail();
  });

  // 触屏 & 鼠标长按 420ms 弹出菜单（移动 >10px 立即取消；与上下滑共用同一取消开关，不抢手势）
  let feedLpTimer = null;
  function cancelFeedLongPress() {
    clearTimeout(feedLpTimer);
    feedLpTimer = null;
  }

  (() => {
    let sx = 0;
    let sy = 0;

    feedStage.addEventListener("pointerdown", (e) => {
      if (state.tab !== "discover" || state.player.open || lpOpen || dlOpen || ddState.open || epSheetState.open) return;
      if (e.button !== undefined && e.button !== 0 && e.pointerType === "mouse") return;
      if (isInteractiveControl(e.target) || e.target?.closest?.("#feed-btn-exit-clean")) return;
      sx = e.clientX;
      sy = e.clientY;
      cancelFeedLongPress();
      feedLpTimer = setTimeout(() => {
        feedLpTimer = null;
        if (dragActive && Math.abs(dragCurY) > 6) return;
        dragActive = false;
        suppressNextVideoClick = true;
        setTimeout(() => { suppressNextVideoClick = false; }, 450);
        haptic("medium");
        openLongPressSheet();
      }, 420);
    }, { passive: true });

    feedStage.addEventListener("pointermove", (e) => {
      if (!feedLpTimer) return;
      if (Math.hypot(e.clientX - sx, e.clientY - sy) > 10) cancelFeedLongPress();
    }, { passive: true });

    feedStage.addEventListener("pointerup", cancelFeedLongPress, { passive: true });
    feedStage.addEventListener("pointercancel", cancelFeedLongPress, { passive: true });
    feedStage.addEventListener("contextmenu", (e) => {
      if (isInteractiveControl(e.target)) return;
      e.preventDefault();
      openLongPressSheet();
    });
  })();

  // ---- 60fps 三屏轨道跟手滑动 + 惯性吸附切换（手机触控 & 桌面滚轮通用） ----
  function fillNeighborSlide(prefix, item, labelText) {
    const bg = $(`feed-${prefix}-bg`);
    const poster = $(`feed-${prefix}-poster`);
    const caption = $(`feed-${prefix}-title`);
    if (!item) {
      bg.style.backgroundImage = "";
      poster.hidden = true;
      poster.removeAttribute("src");
      caption.textContent = "";
      return;
    }
    caption.textContent = labelText || item.title || "";
    if (item.cover && coverCache.has(item.cover)) {
      const u = coverCache.get(item.cover);
      bg.style.backgroundImage = `url("${u}")`;
      poster.src = u;
      poster.hidden = false;
    } else {
      bg.style.backgroundImage = "";
      poster.hidden = true;
      if (item.cover) {
        resolveCoverUrl(item.cover).then((u) => {
          if (!u) return;
          bg.style.backgroundImage = `url("${u}")`;
          poster.src = u;
          poster.hidden = false;
        });
      }
    }
  }

  function prepareNeighborSlides() {
    if (state.discover.seriesLock) {
      const it = state.discover.items[state.discover.currentIdx];
      const eps = (state.discover.currentDetail && state.discover.currentDetail.episodes) || [];
      const curEp = state.discover.currentEpIndex;
      const prevEp = curEp > 0 ? eps[curEp - 1] : null;
      const nextEp = curEp + 1 < eps.length ? eps[curEp + 1] : null;
      fillNeighborSlide("prev", prevEp ? it : null, prevEp ? `${it.title} · 第${prevEp.vidIndex || curEp}集` : "");
      fillNeighborSlide("next", nextEp ? it : null, nextEp ? `${it.title} · 第${nextEp.vidIndex || (curEp + 2)}集` : "");
    } else {
      const prevIt = state.discover.currentIdx > 0 ? state.discover.items[state.discover.currentIdx - 1] : null;
      const nextIt = state.discover.items[state.discover.currentIdx + 1] || null;
      fillNeighborSlide("prev", prevIt, prevIt ? prevIt.title : "");
      fillNeighborSlide("next", nextIt, nextIt ? nextIt.title : "");
    }
  }

  function setTrackY(px, animate) {
    feedTrack.classList.toggle("animating", Boolean(animate));
    feedTrack.style.transform = `translate3d(0, ${px}px, 0)`;
  }

  function canStepDirection(delta) {
    if (state.discover.seriesLock) {
      const eps = (state.discover.currentDetail && state.discover.currentDetail.episodes) || [];
      const t = state.discover.currentEpIndex + delta;
      return t >= 0 && t < eps.length;
    }
    if (delta < 0) return state.discover.currentIdx > 0;
    // 推荐流永远允许向下刷（到达队列末尾时 stepFeed 会自动无限续拉）
    return state.discover.items.length > 0;
  }

  function commitSlideStep(delta) {
    if (feedAnimating) return;
    if (!canStepDirection(delta)) {
      setTrackY(0, true);
      if (delta < 0) toast(state.discover.seriesLock ? "已经是本剧第 1 集了" : "已经是第一部了");
      else if (state.discover.seriesLock) toast("本剧已全集看完，点左上角返回推荐");
      return;
    }
    prepareNeighborSlides();
    feedAnimating = true;
    const h = feedStage.clientHeight || window.innerHeight || 720;
    const targetY = delta > 0 ? -h : h;

    // 强制下一帧启动 CSS 弹簧过渡，避免从 0 直接跳变无动画
    requestAnimationFrame(() => {
      setTrackY(targetY, true);
    });

    const finish = () => {
      clearTimeout(feedAnimTimer);
      feedAnimTimer = null;
      feedTrack.removeEventListener("transitionend", onEnd);
      feedTrack.classList.remove("animating");
      feedTrack.style.transform = "translate3d(0, 0, 0)";
      feedAnimating = false;
      stepFeed(delta, true);
    };
    const onEnd = (ev) => {
      if (ev.target === feedTrack) finish();
    };
    feedTrack.addEventListener("transitionend", onEnd);
    feedAnimTimer = setTimeout(finish, 240);
  }

  // 鼠标滚轮切剧（带丝滑上下过渡）
  let lastWheelAt = 0;
  feedStage.addEventListener("wheel", (e) => {
    if (state.tab !== "discover" || state.player.open || feedAnimating) return;
    if (e.target && e.target.closest && e.target.closest("#comment-drawer")) return;
    const now = Date.now();
    if (now - lastWheelAt < 380 || Math.abs(e.deltaY) < 18) return;
    lastWheelAt = now;
    commitSlideStep(e.deltaY > 0 ? 1 : -1);
  }, { passive: true });

  // 手机触摸跟手拖拽 + 速度惯性判定（纵向切剧/切集 + 横向切频道/进出单剧连续播放）
  let dragActive = false;
  let dragStartY = 0;
  let dragStartX = 0;
  let dragStartAt = 0;
  let dragCurY = 0;
  let dragCurX = 0;
  let dragLockedAxis = "";
  let dragRaf = 0;

  const CHANNEL_ORDER = ["36", "39", "16"]; // 漫剧(36) -> 真人剧(39) -> 推荐(16)

  function switchDiscoverChannel(chId) {
    if (state.discover.channel === chId && !state.discover.seriesLock) return;
    haptic("selection");
    state.discover.seriesLock = false;
    syncSeriesLockUI();
    state.discover.channel = chId;
    $("discover-channels").querySelectorAll(".chip").forEach((c) => {
      c.classList.toggle("active", c.dataset.channel === chId);
    });
    loadDiscover(true);
  }

  function enterSeriesContinuousMode() {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    haptic("medium");
    state.discover.seriesLock = true;
    syncSeriesLockUI();
    prepareNeighborSlides();
    toast(`已进入《${it.title || "当前剧"}》连续播放 · 上下滑切集，左滑退出`);
  }

  function exitSeriesContinuousMode() {
    haptic("light");
    const backTab = state.discover.returnTab;
    state.discover.seriesLock = false;
    state.discover.returnTab = "";
    syncSeriesLockUI();
    prepareNeighborSlides();
    if (backTab && backTab !== "discover") {
      switchTab(backTab);
    } else {
      toast("已退出连续播放，返回推荐主界面");
    }
  }

  function isInteractiveControl(target) {
    if (!target || !target.closest) return false;
    return Boolean(
      target.closest("#comment-drawer") ||
      target.closest(".feed-progress-wrap") ||
      target.closest(".feed-bottom-bar") ||
      target.closest(".feed-top-bar") ||
      target.closest(".feed-rail") ||
      target.closest("#feed-btn-episodes") ||
      target.closest("#feed-btn-mobile-danmaku") ||
      target.closest("#feed-intro-row") ||
      target.closest(".feed-title-row") ||
      target.closest("#feed-sub") ||
      target.closest("#feed-mobile-full-bar")
    );
  }

  feedStage.addEventListener("touchstart", (e) => {
    if (state.tab !== "discover" || state.player.open || lpOpen || dlOpen || ddState.open || epSheetState.open) return;
    if (feedAnimating) {
      // 兜底防止上次动画未完成导致卡死
      clearTimeout(feedAnimTimer);
      feedAnimTimer = null;
      feedTrack.classList.remove("animating");
      feedTrack.style.transform = "translate3d(0, 0, 0)";
      feedAnimating = false;
    }
    if (!e.touches || e.touches.length !== 1) return;
    if (isInteractiveControl(e.target)) return;
    dragActive = true;
    dragStartY = e.touches[0].clientY;
    dragStartX = e.touches[0].clientX;
    dragStartAt = performance.now();
    dragCurY = 0;
    dragCurX = 0;
    dragLockedAxis = "";
    feedTrack.classList.remove("animating");
    prepareNeighborSlides();
  }, { passive: true });

  feedStage.addEventListener("touchmove", (e) => {
    if (!dragActive || !e.touches || e.touches.length !== 1) return;
    const dyRaw = e.touches[0].clientY - dragStartY;
    const dxRaw = e.touches[0].clientX - dragStartX;
    if (!dragLockedAxis) {
      if (Math.abs(dyRaw) < 6 && Math.abs(dxRaw) < 6) return;
      dragLockedAxis = Math.abs(dyRaw) >= Math.abs(dxRaw) ? "y" : "x";
    }
    cancelFeedLongPress();
    if (dragLockedAxis === "x") {
      dragCurX = dxRaw;
      if (e.cancelable) e.preventDefault();
      // 横滑 60fps 轻量跟手视觉反馈，松手自动吸附切换或回弹
      if (!dragRaf) {
        dragRaf = requestAnimationFrame(() => {
          dragRaf = 0;
          const visualX = Math.max(-72, Math.min(72, dragCurX * 0.28));
          feedTrack.style.transform = `translate3d(${visualX}px, 0, 0)`;
        });
      }
      return;
    }
    if (e.cancelable) e.preventDefault();

    const dir = dyRaw < 0 ? 1 : -1;
    // 边界橡皮筋阻尼，其余 1:1 紧跟手指
    dragCurY = canStepDirection(dir) ? dyRaw : dyRaw * 0.3;
    if (!dragRaf) {
      dragRaf = requestAnimationFrame(() => {
        dragRaf = 0;
        feedTrack.style.transform = `translate3d(0, ${dragCurY}px, 0)`;
      });
    }
  }, { passive: false });

  function endTouchDrag() {
    if (!dragActive) return;
    dragActive = false;
    if (dragRaf) {
      cancelAnimationFrame(dragRaf);
      dragRaf = 0;
    }
    const dt = Math.max(16, performance.now() - dragStartAt);

    // 横向滑动手势处理
    if (dragLockedAxis === "x") {
      // 丝滑回正横向跟手偏移
      setTrackY(0, true);
      setTimeout(() => feedTrack.classList.remove("animating"), 230);
      const vx = dragCurX / dt;
      const triggered = Math.abs(dragCurX) > 58 || (Math.abs(vx) > 0.32 && Math.abs(dragCurX) > 26);
      if (triggered) {
        if (state.discover.seriesLock) {
          // 已在单剧连续播放内：左滑（或从左边缘右滑）退出回到主界面
          exitSeriesContinuousMode();
        } else {
          // 主界面：左右切换「漫剧 / 真人剧 / 推荐」，到达边界继续滑则直接进入当前剧连续播放
          const curChIdx = Math.max(0, CHANNEL_ORDER.indexOf(state.discover.channel));
          if (dragCurX < 0) {
            // 手指向左滑：向右侧频道切换；已在最右侧「推荐」则进入本剧连续播放
            if (curChIdx + 1 < CHANNEL_ORDER.length) {
              switchDiscoverChannel(CHANNEL_ORDER[curChIdx + 1]);
            } else {
              enterSeriesContinuousMode();
            }
          } else {
            // 手指向右滑：从左边缘/剧集区右滑若在最左侧「漫剧」则进入连续播放，否则切到左侧频道
            if (curChIdx - 1 >= 0) {
              switchDiscoverChannel(CHANNEL_ORDER[curChIdx - 1]);
            } else {
              enterSeriesContinuousMode();
            }
          }
        }
      }
      return;
    }

    if (dragLockedAxis !== "y" || Math.abs(dragCurY) < 4) {
      setTrackY(0, false);
      return;
    }
    const vy = dragCurY / dt; // px/ms
    const h = feedStage.clientHeight || window.innerHeight || 720;
    const dir = dragCurY < 0 ? 1 : -1;
    const shouldCommit =
      canStepDirection(dir) &&
      (Math.abs(dragCurY) > h * 0.16 || (Math.abs(vy) > 0.35 && Math.abs(dragCurY) > 28));

    if (shouldCommit) {
      commitSlideStep(dir);
    } else {
      // 丝滑回弹到原位
      setTrackY(0, true);
      setTimeout(() => feedTrack.classList.remove("animating"), 290);
    }
  }

  feedStage.addEventListener("touchend", endTouchDrag, { passive: true });
  feedStage.addEventListener("touchcancel", endTouchDrag, { passive: true });

  function syncSeriesLockUI() {
    const locked = state.discover.seriesLock;
    feedStage.classList.toggle("series-locked", locked);
    $("discover-channels").hidden = locked;
    $("feed-btn-exit-series").hidden = !locked;
    const topActions = $("feed-series-actions");
    if (topActions) topActions.hidden = !locked;
    if (locked) {
      const eps = (state.discover.currentDetail && state.discover.currentDetail.episodes) || [];
      const ep = eps[state.discover.currentEpIndex];
      const epNum = (ep && ep.vidIndex) || (state.discover.currentEpIndex + 1);
      $("feed-exit-label").textContent = `第${epNum}集`;
    }
  }

  const topRateBtn = $("feed-btn-top-rate");
  if (topRateBtn) {
    const rateSteps = [1, 1.25, 1.5, 2, 3, 0.75];
    topRateBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      const idx = rateSteps.indexOf(Number(state.discover.rate));
      const next = rateSteps[(idx + 1) % rateSteps.length];
      state.discover.rate = next;
      localStorage.setItem("hg:rate", String(next));
      $("feed-sel-rate").value = String(next);
      feedVideo.playbackRate = next;
      syncFeedLabels(0);
      syncLongPressUI();
      toast(`已切换 ${next}x 倍速`);
    });
  }

  const topMoreBtn = $("feed-btn-top-more");
  if (topMoreBtn) {
    topMoreBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      openLongPressSheet();
    });
  }

  $("feed-btn-exit-series").addEventListener("click", exitSeriesContinuousMode);

  $("discover-channels").addEventListener("click", (e) => {
    const btn = e.target.closest(".chip");
    if (!btn) return;
    switchDiscoverChannel(btn.dataset.channel);
  });

  // 全项目左边缘右滑返回（作品详情页 + 评论抽屉下滑关闭）
  (() => {
    const ddEl = $("drama-detail-overlay");
    if (ddEl) {
      let sx = 0, sy = 0, active = false;
      ddEl.addEventListener("touchstart", (e) => {
        if (!ddState.open || !e.touches || e.touches.length !== 1) return;
        sx = e.touches[0].clientX;
        sy = e.touches[0].clientY;
        active = sx < 38;
      }, { passive: true });
      ddEl.addEventListener("touchend", (e) => {
        if (!active || !e.changedTouches || !e.changedTouches[0]) return;
        active = false;
        const dx = e.changedTouches[0].clientX - sx;
        const dy = Math.abs(e.changedTouches[0].clientY - sy);
        if (dx > 72 && dx > dy * 1.4) {
          haptic("light");
          closeDramaDetail(true);
        }
      }, { passive: true });
    }
    const cmtHead = document.querySelector(".comment-drawer-head");
    if (cmtHead) {
      let sy = 0, active = false;
      cmtHead.addEventListener("touchstart", (e) => {
        if (!state.comments.open || !e.touches || e.touches.length !== 1) return;
        sy = e.touches[0].clientY;
        active = true;
      }, { passive: true });
      cmtHead.addEventListener("touchend", (e) => {
        if (!active || !e.changedTouches || !e.changedTouches[0]) return;
        active = false;
        if (e.changedTouches[0].clientY - sy > 55) {
          haptic("light");
          closeCommentDrawer();
        }
      }, { passive: true });
    }

    // 通用水平滑切 Tab 绑定器（剧场 / 榜单 / 我的 全部支持左右丝滑切页）
    function bindHorizontalTabSwipe(pageEl, onSwipe) {
      if (!pageEl) return;
      let sx = 0, sy = 0, startAt = 0, tracking = false;
      pageEl.addEventListener("touchstart", (e) => {
        if (!e.touches || e.touches.length !== 1) return;
        // 避开横向滚动的 Tab 行本身，防止与标签条横向滚动打架
        if (e.target && e.target.closest && e.target.closest(".theater-cat-row, .rank-tab-row, .chip-row, .ep-sheet-chunks")) {
          tracking = false;
          return;
        }
        tracking = true;
        sx = e.touches[0].clientX;
        sy = e.touches[0].clientY;
        startAt = performance.now();
      }, { passive: true });
      pageEl.addEventListener("touchend", (e) => {
        if (!tracking || !e.changedTouches || !e.changedTouches[0]) return;
        tracking = false;
        const dx = e.changedTouches[0].clientX - sx;
        const dy = Math.abs(e.changedTouches[0].clientY - sy);
        const dt = Math.max(16, performance.now() - startAt);
        const vx = Math.abs(dx) / dt;
        if (Math.abs(dx) > dy * 1.45 && (Math.abs(dx) > 56 || (vx > 0.35 && Math.abs(dx) > 30))) {
          onSwipe(dx < 0 ? 1 : -1); // 手指左滑(+1切右项)，手指右滑(-1切左项)
        }
      }, { passive: true });
    }

    // 1. 剧场页左右滑：切换「找剧 / 真人剧 / 漫剧 / 热播 / 新剧」
    bindHorizontalTabSwipe($("page-browse"), (delta) => {
      const btns = Array.from(document.querySelectorAll("#theater-cats .theater-cat"));
      if (!btns.length) return;
      const cur = Math.max(0, btns.findIndex((b) => b.classList.contains("active")));
      const next = cur + delta;
      if (next < 0 || next >= btns.length) return;
      haptic("selection");
      btns[next].click();
      btns[next].scrollIntoView({ behavior: "smooth", inline: "center", block: "nearest" });
    });

    // 2. 榜单页左右滑：切换二级子榜（滑到边界自动切一级主榜）
    bindHorizontalTabSwipe($("page-rank"), (delta) => {
      const tabs = state.rank.tabs || [];
      if (!tabs.length) return;
      const curTab = tabs[state.rank.tabIdx];
      const subs = (curTab && curTab.subs) || [];
      const nextSub = state.rank.subIdx + delta;
      if (subs.length > 1 && nextSub >= 0 && nextSub < subs.length) {
        haptic("selection");
        state.rank.subIdx = nextSub;
        renderRankTabs();
        loadRank(true);
        const activeSub = document.querySelector("#rank-subs .rank-tab-btn.active");
        if (activeSub) activeSub.scrollIntoView({ behavior: "smooth", inline: "center", block: "nearest" });
      } else {
        const nextTab = state.rank.tabIdx + delta;
        if (nextTab < 0 || nextTab >= tabs.length) return;
        haptic("selection");
        state.rank.tabIdx = nextTab;
        const newSubs = (tabs[nextTab] && tabs[nextTab].subs) || [];
        state.rank.subIdx = delta < 0 && newSubs.length > 0 ? newSubs.length - 1 : 0;
        renderRankTabs();
        loadRank(true);
        const activePrimary = document.querySelector("#rank-tabs .rank-tab-btn.active");
        if (activePrimary) activePrimary.scrollIntoView({ behavior: "smooth", inline: "center", block: "nearest" });
      }
    });

    // 3. 我的页左右滑：切换「历史 / 收藏」
    bindHorizontalTabSwipe($("page-library"), (delta) => {
      const btns = Array.from(document.querySelectorAll("#library-tabs .chip"));
      if (btns.length < 2) return;
      const cur = Math.max(0, btns.findIndex((b) => b.classList.contains("active")));
      const next = cur + delta;
      if (next < 0 || next >= btns.length) return;
      haptic("selection");
      btns[next].click();
    });
  })();

  async function stepFeed(delta, immediate = false) {
    // 若已进入单剧追剧锁定态：上下滑只切本剧上一集/下一集，不跳别的剧
    if (state.discover.seriesLock) {
      const it = state.discover.items[state.discover.currentIdx];
      const detail = state.discover.currentDetail;
      const eps = (detail && detail.episodes) || [];
      if (it && detail && eps.length > 0) {
        const targetEpIdx = state.discover.currentEpIndex + delta;
        if (targetEpIdx < 0) {
          toast("已经是本剧第 1 集了，点左上角可返回推荐");
          return;
        }
        if (targetEpIdx >= eps.length) {
          toast("本剧已全集看完，点左上角返回推荐刷其他剧");
          return;
        }
        await playFeedEpisode(it, detail, targetEpIdx, eps[targetEpIdx]);
        prepareNeighborSlides();
        return;
      }
    }

    const next = state.discover.currentIdx + delta;
    if (next < 0) {
      toast("已经是第一部了");
      return;
    }
    if (next >= state.discover.items.length) {
      await loadDiscover(false);
      if (next >= state.discover.items.length) return;
    }
    playFeedAt(next, 0, immediate);
    // 剩余不足 4 部时提前后台无限续拉，保证永远滑不到底
    if (next >= state.discover.items.length - 4 && !state.discover.loading) {
      loadDiscover(false);
    }
  }

  async function resolveItemVid(it) {
    if (it.vid) return it.vid;
    const detail = await invoke("get_series_detail", { seriesId: it.seriesId });
    const first = detail && detail.episodes && detail.episodes[0];
    if (first && first.vid) {
      it.vid = first.vid;
      return first.vid;
    }
    throw new Error("未找到可播放剧集");
  }

  async function playNextEpisodeInFeed() {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    const token = state.discover.playToken;
    let detail = state.discover.currentDetail;
    if (!detail || detail.meta?.seriesId !== it.seriesId) {
      try {
        detail = await invoke("get_series_detail", { seriesId: it.seriesId });
        if (token !== state.discover.playToken) return;
        state.discover.currentDetail = detail;
      } catch {
        stepFeed(1);
        return;
      }
    }
    const eps = (detail && detail.episodes) || [];
    const nextEpIdx = state.discover.currentEpIndex + 1;
    if (nextEpIdx < eps.length) {
      const nextEp = eps[nextEpIdx];
      // 第一集看完自动续播后续集数时，锁定进入单剧追剧模式
      state.discover.seriesLock = true;
      await playFeedEpisode(it, detail, nextEpIdx, nextEp);
    } else {
      // 整部剧全部看完，退出追剧锁定并切到下一部推荐剧
      state.discover.seriesLock = false;
      syncSeriesLockUI();
      stepFeed(1);
    }
  }

  async function playFeedEpisode(it, detail, epIdx, ep) {
    const token = ++state.discover.playToken;
    state.discover.currentEpIndex = epIdx;
    syncSeriesLockUI();
    const eps = (detail && detail.episodes) || [];
    const epNum = ep.vidIndex || (epIdx + 1);

    clearTimeout(feedLoadTimer);
    clearDanmaku();
    feedVideo.pause();
    feedVideo.removeAttribute("src");
    feedVideo.load();

    const totalCnt = eps.length || it.episodeCnt || 0;
    const epInfo = totalCnt ? `第${epNum}集 / 全${totalCnt}集` : `第${epNum}集`;
    $("feed-sub").textContent = [epInfo, it.heatText || ""].filter(Boolean).join(" · ");
    const fullBarText = $("feed-mobile-full-text");
    if (fullBarText) {
      fullBarText.textContent = totalCnt ? `选集 · 第${epNum}集 / 全${totalCnt}集` : `选集 · 第${epNum}集`;
    }
    state.discover.stats = {
      digg: ep.diggCount || 0,
      comment: ep.commentCount || 0,
      follow: detail.followedCnt || (detail.meta && detail.meta.followedCnt) || 0,
      vid: ep.vid,
      seriesId: it.seriesId,
    };
    closeCommentDrawer();
    refreshFeedStatsUI();

    feedStatus.textContent = `正在加载第 ${epNum} 集...`;
    feedStatus.hidden = false;
    feedPlayIndicator.hidden = true;
    feedProgressFill.style.width = "0%";
    feedTime.textContent = "00:00 / 00:00";

    const def = state.discover.quality ? Number(state.discover.quality) : null;
    try {
      const res = await invoke("prepare_stream", { vid: ep.vid, definition: def });
      if (token !== state.discover.playToken) return;
      syncFeedLabels(res.definition);
      feedVideo.src = res.url;
      feedVideo.playbackRate = state.discover.rate;
      if (state.tab === "discover" && !state.player.open) {
        await feedVideo.play().catch(() => {});
      }
      if (token === state.discover.playToken && feedVideo.readyState >= 2) {
        feedPoster.hidden = true;
        feedStatus.hidden = true;
      }

      // 记录本地观看历史
      invoke("save_history", {
        item: {
          seriesId: it.seriesId,
          title: it.title || "",
          cover: it.cover || "",
          episode: epNum,
          vid: ep.vid || "",
          totalEpisodes: totalCnt,
          positionSec: 0,
          durationSec: ep.duration || 0,
          updatedAt: Date.now(),
        },
      }).catch(() => {});

      // 异步拉本集弹幕
      invoke("get_danmaku", { vid: ep.vid, seriesId: it.seriesId, durationMs: (ep.duration || 180) * 1000 })
        .then((list) => {
          if (token !== state.discover.playToken || !Array.isArray(list)) return;
          state.discover.danmakuItems = list;
          state.discover.danmakuCursor = 0;
        })
        .catch(() => {});

      // Lazy-Drain 预热同剧下一集：仅缓存 128KB 头包（零带宽抢占，切集 0ms 秒播）
      setTimeout(() => {
        if (token !== state.discover.playToken) return;
        const ahead = eps[epIdx + 1];
        if (ahead && ahead.vid) {
          invoke("prepare_stream", { vid: ahead.vid, definition: def, lazy: true }).catch(() => {});
        }
      }, 450);
    } catch (err) {
      if (token !== state.discover.playToken) return;
      feedStatus.textContent = `第 ${epNum} 集播放失败: ` + err;
    }
  }

  async function playFeedAt(idx, seekTo = 0, immediate = false) {
    const it = state.discover.items[idx];
    if (!it) return;
    state.discover.currentIdx = idx;
    state.discover.currentDetail = null;
    state.discover.currentEpIndex = 0;
    state.discover.seriesLock = false;
    syncSeriesLockUI();
    markSeriesSeen(it.seriesId);
    const token = ++state.discover.playToken;

    // 1. 第一毫秒立即停止并卸载上一个视频，彻底杜绝快速滑动时残留旧画面/旧声音
    clearTimeout(feedLoadTimer);
    clearDanmaku();
    feedVideo.pause();
    feedVideo.removeAttribute("src");
    feedVideo.load();

    $("feed-title").textContent = it.title || "未命名短剧";
    const badgeEl = $("feed-badge");
    const badgeText = it.badge || it.seasonTag || "";
    badgeEl.textContent = badgeText;
    badgeEl.hidden = !badgeText;
    const epInfo = it.episodeCnt ? `全${it.episodeCnt}集` : "";
    $("feed-sub").textContent = [epInfo, it.heatText || ""].filter(Boolean).join(" · ");
    $("feed-tags").textContent = (it.tags || []).slice(0, 4).map((t) => `#${t}`).join("  ");
    $("feed-intro-row").hidden = true;
    $("feed-intro-text").textContent = "";
    $("feed-intro-text").classList.remove("expanded");
    $("feed-intro-expand").textContent = "展开";
    $("feed-btn-episodes").textContent = it.episodeCnt ? `选集 (${it.episodeCnt}) ›` : "选集 ›";
    const fullBarText = $("feed-mobile-full-text");
    if (fullBarText) {
      const kindName = Number(it.contentType) === 1004 ? "漫剧" : "短剧";
      fullBarText.textContent = it.episodeCnt ? `观看完整${kindName} · 全${it.episodeCnt}集` : `观看完整${kindName}`;
    }
    state.discover.stats = {
      digg: 0,
      comment: it.commentCount || 0,
      follow: 0,
      vid: it.vid || "",
      seriesId: it.seriesId,
    };
    closeCommentDrawer();
    refreshFeedStatsUI();

    feedStatus.textContent = "正在加载推荐视频...";
    feedStatus.hidden = false;
    feedPlayIndicator.hidden = true;
    feedProgressFill.style.width = "0%";
    feedTime.textContent = "00:00 / 00:00";

    // 2. 立即切换当前剧集封面海报与背景模糊图（等待首帧渲染前不黑屏）
    if (it.cover && coverCache.has(it.cover)) {
      const cachedUrl = coverCache.get(it.cover);
      feedBg.style.backgroundImage = `url("${cachedUrl}")`;
      feedPoster.src = cachedUrl;
      feedPoster.hidden = false;
    } else {
      feedPoster.hidden = true;
      if (it.cover) {
        resolveCoverUrl(it.cover).then((u) => {
          if (token === state.discover.playToken && u) {
            feedBg.style.backgroundImage = `url("${u}")`;
            if (!feedVideo.src || feedVideo.readyState < 2) {
              feedPoster.src = u;
              feedPoster.hidden = false;
            }
          }
        });
      }
    }

    // 3. 140ms 轻量防抖：连续快速连滑时跳过中间项的流请求，只拉最终停下来的那一部
    const startStream = async () => {
      if (token !== state.discover.playToken) return;
      const def = state.discover.quality ? Number(state.discover.quality) : null;
      try {
        const vid = await resolveItemVid(it);
        if (token !== state.discover.playToken) return;
        const res = await invoke("prepare_stream", { vid, definition: def });
        if (token !== state.discover.playToken) return;
        syncFeedLabels(res.definition);
        feedVideo.src = res.url;
        feedVideo.playbackRate = state.discover.rate;
        if (seekTo > 0) {
          feedVideo.addEventListener("loadedmetadata", () => {
            if (token === state.discover.playToken) feedVideo.currentTime = seekTo;
          }, { once: true });
        }
        if (state.tab === "discover" && !state.player.open) {
          await feedVideo.play().catch(() => {});
        }
        if (token === state.discover.playToken && feedVideo.readyState >= 2) {
          feedPoster.hidden = true;
          feedStatus.hidden = true;
        }

        // 起播后异步静默补齐点赞数 / 评论数 / 收藏数与弹幕（不阻塞首帧传输）
        invoke("get_danmaku", { vid, seriesId: it.seriesId, durationMs: 180000 })
          .then((list) => {
            if (token !== state.discover.playToken || !Array.isArray(list)) return;
            state.discover.danmakuItems = list;
            state.discover.danmakuCursor = 0;
          })
          .catch(() => {});

        invoke("get_series_detail", { seriesId: it.seriesId })
          .then((detail) => {
            if (token !== state.discover.playToken || !detail) return;
            state.discover.currentDetail = detail;
            const eps = detail.episodes || [];
            const epIdx = Math.max(0, eps.findIndex((e) => e.vid === vid));
            state.discover.currentEpIndex = epIdx;
            const ep = eps[epIdx] || eps[0];
            const epNum = (ep && ep.vidIndex) || (epIdx + 1);
            const totalCnt = eps.length || it.episodeCnt || 0;
            const epInfo = totalCnt ? `第${epNum}集 / 全${totalCnt}集` : `第${epNum}集`;
            $("feed-sub").textContent = [epInfo, it.heatText || ""].filter(Boolean).join(" · ");
            const introStr = ((detail.meta && detail.meta.intro) || "").trim();
            if (introStr) {
              $("feed-intro-text").textContent = introStr;
              $("feed-intro-row").hidden = false;
            }
            state.discover.stats = {
              digg: ep ? ep.diggCount || 0 : 0,
              comment: (ep && ep.commentCount) || it.commentCount || 0,
              follow: detail.followedCnt || (detail.meta && detail.meta.followedCnt) || 0,
              vid: (ep && ep.vid) || vid,
              seriesId: it.seriesId,
            };
            refreshFeedStatsUI();
          })
          .catch(() => {});

      // 异步预热下一条封面 + Lazy-Drain 128KB 首包（不抢当前播放带宽，下滑即秒播）
      prepareNeighborSlides();
      setTimeout(async () => {
        if (token !== state.discover.playToken) return;
        const nextIt = state.discover.items[idx + 1];
        if (!nextIt) return;
        if (nextIt.cover) resolveCoverUrl(nextIt.cover).then(() => prepareNeighborSlides());
        try {
          const nextVid = nextIt.vid || await resolveItemVid(nextIt);
          if (token !== state.discover.playToken || !nextVid) return;
          invoke("prepare_stream", { vid: nextVid, definition: def, lazy: true }).catch(() => {});
        } catch {}
      }, 450);
      } catch (err) {
        if (token !== state.discover.playToken) return;
        const msg = String(err || "");
        if (msg.includes("分集列表为空")) {
          // 未上线/预约中预告剧在推荐流中自动跳过，不卡死在报错提示上
          markSeriesSeen(it.seriesId);
          feedStatus.textContent = "该剧暂未上线，正在切换下一部...";
          setTimeout(() => {
            if (token === state.discover.playToken) stepFeed(1, true);
          }, 350);
          return;
        }
        feedStatus.textContent = "播放失败: " + err;
      }
    };

    feedLoadTimer = setTimeout(startStream, (immediate || seekTo > 0) ? 0 : 120);
  }

  let discoverInflight = null;
  let discoverGen = 0;

  function loadFeedSnapshot(ck) {
    try {
      const raw = localStorage.getItem(`hg:feed-snap:${ck}`);
      if (!raw) return [];
      const arr = JSON.parse(raw);
      if (!Array.isArray(arr)) return [];
      return arr.filter((it) => it && it.seriesId && !seenHistorySet.has(it.seriesId));
    } catch {
      return [];
    }
  }

  function saveFeedSnapshot(ck, items) {
    try {
      const unseen = (items || [])
        .filter((it) => it && it.seriesId && !seenHistorySet.has(it.seriesId))
        .slice(0, 16);
      if (unseen.length > 0) {
        localStorage.setItem(`hg:feed-snap:${ck}`, JSON.stringify(unseen));
      }
    } catch {}
  }

  async function loadDiscover(reset, forceRefresh = false) {
    if (!reset && discoverInflight) return discoverInflight;
    const ck = state.discover.channel;

    if (reset) {
      discoverGen++;
      clearTimeout(feedLoadTimer);
      clearDanmaku();
      feedVideo.pause();
      feedVideo.removeAttribute("src");
      feedVideo.load();
      feedPoster.hidden = true;
      feedPlayIndicator.hidden = true;
      closeCommentDrawer();
    }
    const gen = discoverGen;

    if (reset && !forceRefresh && pageCache.discover.has(ck)) {
      const hit = pageCache.discover.get(ck);
      state.discover.items = hit.items.slice();
      state.discover.nextOffset = hit.nextOffset;
      state.discover.sessionId = hit.sessionId;
      state.discover.hasMore = true;
      state.discover.currentIdx = 0;
      state.discover.loading = false;
      if (state.discover.items.length > 0) playFeedAt(0, 0, true);
      return;
    }

    // 冷启动 0ms 秒开：直接用上次缓存的未看高质量推荐快照起播，同时后台静默刷新最新推荐流
    if (reset && !forceRefresh) {
      const snap = loadFeedSnapshot(ck);
      if (snap.length > 0) {
        state.discover.items = snap;
        state.discover.currentIdx = 0;
        state.discover.nextOffset = 0;
        state.discover.sessionId = "";
        state.discover.browseFallbackOffset = 0;
        state.discover.browseFallbackSession = "";
        state.discover.hasMore = true;
        state.discover.loading = false;
        playFeedAt(0, 0, true);
        setTimeout(() => {
          if (gen === discoverGen && !state.discover.loading) {
            loadDiscover(false);
          }
        }, 500);
        return;
      }
    }

    state.discover.loading = true;
    let startedFirstPlay = false;

    if (reset) {
      state.discover.items = [];
      state.discover.currentIdx = 0;
      state.discover.nextOffset = 0;
      state.discover.sessionId = "";
      state.discover.browseFallbackOffset = 0;
      state.discover.browseFallbackSession = "";
      state.discover.hasMore = true;
      feedStatus.textContent = "正在加载推荐流...";
      feedStatus.hidden = false;
    }

    const run = (async () => {
      try {
        const beforeLen = state.discover.items.length;
        const targetCount = reset ? 8 : beforeLen + 8;
        const seen = new Set(state.discover.items.map((x) => x.seriesId));

        const matchChannel = (it) => {
          if (!it || !it.seriesId) return false;
          const ct = Number(it.contentType || 0);
          if (ck === "36") return ct === 1004 || ct === 0;
          if (ck === "39") return ct === 1 || ct === 0;
          return true;
        };

        const parseHeatVal = (s) => {
          const m = String(s || "").match(/([\d.]+)\s*(亿|万)?/);
          if (!m) return 0;
          const num = parseFloat(m[1]) || 0;
          if (m[2] === "亿") return num * 1e8;
          if (m[2] === "万") return num * 1e4;
          return num;
        };

        const qualityScore = (it) => {
          const heat = parseHeatVal(it.heatText);
          const play = Number(it.playCnt || 0);
          const score = Number(it.score || 0);
          const cmt = Number(it.commentCount || 0);
          const badgeBonus = it.badge ? 500000 : 0;
          return heat + play * 2 + cmt * 300 + (score >= 8.0 ? score * 80000 : 0) + badgeBonus;
        };

        const isHighQuality = (it) => {
          const heat = parseHeatVal(it.heatText);
          const play = Number(it.playCnt || 0);
          const score = Number(it.score || 0);
          const cmt = Number(it.commentCount || 0);
          return heat >= 800000 || play >= 100000 || score >= 7.8 || cmt >= 50 || Boolean(it.badge);
        };

        const pushRanked = (pool) => {
          // 高质量池按热度/收藏排序；命中用户「不感兴趣」屏蔽分类的剧大幅降权
          const scoreWithPref = (it) => {
            let sc = qualityScore(it);
            if (dislikedTagsSet.size > 0 && Array.isArray(it.tags)) {
              const hit = it.tags.some((t) => dislikedTagsSet.has(String(t)));
              if (hit) sc *= 0.08;
            }
            return sc * (0.82 + Math.random() * 0.36);
          };
          pool.sort((a, b) => scoreWithPref(b) - scoreWithPref(a));
          for (const it of pool) {
            if (!seen.has(it.seriesId)) {
              seen.add(it.seriesId);
              state.discover.items.push(it);
            }
          }
        };

        // 1. 拉取官方推荐流（首屏只跑 1 轮立刻起播，绝不串行死等 3 轮）
        const fallbackSeen = [];
        const lowQualPool = [];
        const maxRounds = reset ? 1 : 2;
        for (let round = 0; round < maxRounds; round++) {
          if (gen !== discoverGen) return;
          const useFresh = !state.discover.hasMore || (!reset && state.discover.nextOffset === 0 && !state.discover.sessionId);
          const page = await invoke("get_recommend", {
            tab: ck,
            sessionId: useFresh ? "" : state.discover.sessionId,
            offset: useFresh ? 0 : state.discover.nextOffset,
            refresh: forceRefresh || (!reset && useFresh),
            filterIds: recentFilterIds(),
          });
          if (gen !== discoverGen) return;
          const incoming = page.items || [];
          const goodBatch = [];
          for (const it of incoming) {
            if (!matchChannel(it) || seen.has(it.seriesId)) continue;
            if (seenHistorySet.has(it.seriesId)) {
              fallbackSeen.push(it);
              continue;
            }
            if (isHighQuality(it)) {
              goodBatch.push(it);
            } else {
              lowQualPool.push(it);
            }
          }
          pushRanked(goodBatch);
          if (page.hasMore && page.nextOffset > 0) {
            state.discover.nextOffset = page.nextOffset;
            state.discover.sessionId = page.sessionId || state.discover.sessionId;
            state.discover.hasMore = true;
          } else {
            state.discover.nextOffset = 0;
            state.discover.sessionId = "";
            state.discover.hasMore = false;
          }

          if (reset && !startedFirstPlay) {
            if (state.discover.items.length === 0 && lowQualPool.length > 0) {
              pushRanked(lowQualPool.splice(0, 4));
            }
            if (state.discover.items.length > 0) {
              startedFirstPlay = true;
              playFeedAt(0, 0, true);
            }
          }

          if (state.discover.items.length >= targetCount) break;
          if (incoming.length === 0) break;
        }

        if (gen !== discoverGen) return;

        // 2. 非首屏续拉或首屏数量不足时，向片库高热度/高收藏/最新榜多轮补水，确保永不断流
        if ((!reset || !startedFirstPlay) && state.discover.items.length < targetCount) {
          let genreFilter = "";
          if (ck === "36" || ck === "39") {
            const wantName = ck === "36" ? "漫剧" : "真人";
            const row0 = state.browse.panel && state.browse.panel[0];
            const found = row0 && (row0.items || []).find((x) => x.name && x.name.includes(wantName));
            genreFilter = found ? found.id : (ck === "36" ? "comic_play" : "short_play");
          }
          const sortModes = ["hot_collect", "hot_score", "latest", ""];
          const sortMode = sortModes[Math.floor((state.discover.browseFallbackOffset || 0) / 20) % sortModes.length];
          const browseFilters = {};
          if (sortMode) browseFilters.sort = sortMode;
          if (genreFilter) browseFilters.genre = genreFilter;
          const dto = await invoke("get_browse", {
            needPanel: false,
            filters: browseFilters,
            offset: state.discover.browseFallbackOffset,
            sessionId: state.discover.browseFallbackSession,
          });
          if (gen !== discoverGen) return;
          const bp = (dto && dto.page) || {};
          const browseGood = [];
          const browseSeenFallback = [];
          for (const it of bp.items || []) {
            if (!matchChannel(it) || seen.has(it.seriesId)) continue;
            if (seenHistorySet.has(it.seriesId)) {
              browseSeenFallback.push(it);
              continue;
            }
            browseGood.push(it);
          }
          pushRanked(browseGood);
          if (state.discover.items.length <= beforeLen && browseSeenFallback.length > 0) {
            pushRanked(browseSeenFallback);
          }
          if (bp.hasMore && bp.nextOffset > state.discover.browseFallbackOffset) {
            state.discover.browseFallbackOffset = bp.nextOffset;
            state.discover.browseFallbackSession = bp.sessionId || state.discover.browseFallbackSession;
          } else {
            // 翻完一轮后重置 offset 继续轮换不同排序，永不枯竭
            state.discover.browseFallbackOffset = 0;
            state.discover.browseFallbackSession = "";
          }
        }

        // 兜底：只要本轮续拉没有新增任何新剧（<= beforeLen），立刻释放次优池或已见池，绝不卡死在最后一条
        if (state.discover.items.length <= beforeLen && lowQualPool.length > 0) {
          pushRanked(lowQualPool);
        }
        if (state.discover.items.length <= beforeLen && fallbackSeen.length > 0) {
          pushRanked(fallbackSeen);
        }

        if (gen !== discoverGen) return;
        pageCache.discover.set(ck, {
          items: state.discover.items.slice(),
          nextOffset: state.discover.nextOffset,
          sessionId: state.discover.sessionId,
          hasMore: true,
        });
        saveFeedSnapshot(ck, state.discover.items);
        if (reset && !startedFirstPlay && state.discover.items.length > 0) {
          playFeedAt(0, 0, true);
        } else if (reset && !startedFirstPlay) {
          feedStatus.textContent = "暂无推荐内容";
        }
      } catch (err) {
        if (gen === discoverGen && !startedFirstPlay) {
          toast("加载推荐失败: " + err);
          if (reset) feedStatus.textContent = "加载失败: " + err;
        }
      } finally {
        if (gen === discoverGen) {
          state.discover.loading = false;
          discoverInflight = null;
        }
      }
    })();
    if (!reset) discoverInflight = run;
    return run;
  }

  // ---- 片库（多维筛选） ----
  $("btn-more-browse").addEventListener("click", () => loadBrowse(false));

  function renderBrowsePanel() {
    const wrap = $("browse-filters");
    if (!state.browse.panel.length) { wrap.innerHTML = ""; return; }
    const firstRow = state.browse.panel[0];
    const curVal = state.browse.filters.genre || "";
    wrap.innerHTML = `<button class="chip ${curVal === "" ? "active" : ""}" data-val="">全部</button>` +
      (firstRow.items || []).map((it) =>
        `<button class="chip ${curVal === it.id ? "active" : ""}" data-val="${esc(it.id)}">${esc(it.name)}</button>`
      ).join("");
    wrap.querySelectorAll(".chip").forEach((b) => {
      b.addEventListener("click", () => {
        state.browse.filters = { genre: b.dataset.val || "" };
        renderBrowsePanel();
        loadBrowse(true);
      });
    });
  }

  async function loadBrowse(reset) {
    if (state.browse.loading) return;
    const grid = $("browse-grid");
    const ck = JSON.stringify(state.browse.filters || {});
    if (reset && pageCache.browse.has(ck)) {
      const hit = pageCache.browse.get(ck);
      state.browse.items = hit.items.slice();
      state.browse.nextOffset = hit.nextOffset;
      state.browse.sessionId = hit.sessionId;
      state.browse.hasMore = hit.hasMore;
      renderCardGrid(grid, state.browse.items, (it) => openSeries(it.seriesId, it.title, it.cover, 1));
      $("btn-more-browse").textContent = "下滑自动加载更多";
      $("btn-more-browse").hidden = !state.browse.hasMore;
      return;
    }
    state.browse.loading = true;
    if (reset) {
      state.browse.items = [];
      state.browse.nextOffset = 0;
      state.browse.sessionId = "";
      $("btn-more-browse").textContent = "加载更多";
      $("btn-more-browse").hidden = true;
      renderSkeletonGrid(grid, 12);
    } else {
      $("btn-more-browse").textContent = "正在加载更多...";
      $("btn-more-browse").hidden = false;
    }
    try {
      const dto = await invoke("get_browse", {
        needPanel: state.browse.panel.length === 0,
        filters: state.browse.filters,
        offset: state.browse.nextOffset,
        sessionId: state.browse.sessionId,
      });
      if (dto.panel && dto.panel.length && state.browse.panel.length === 0) {
        state.browse.panel = dto.panel;
        renderBrowsePanel();
      }
      const page = dto.page || {};
      state.browse.items = reset ? (page.items || []) : state.browse.items.concat(page.items || []);
      state.browse.nextOffset = page.nextOffset || 0;
      state.browse.sessionId = page.sessionId || state.browse.sessionId;
      state.browse.hasMore = Boolean(page.hasMore);
      pageCache.browse.set(ck, {
        items: state.browse.items.slice(),
        nextOffset: state.browse.nextOffset,
        sessionId: state.browse.sessionId,
        hasMore: state.browse.hasMore,
      });
      renderCardGrid(grid, state.browse.items, (it) => openSeries(it.seriesId, it.title, it.cover, 1));
      $("btn-more-browse").textContent = "下滑自动加载更多";
      $("btn-more-browse").hidden = !state.browse.hasMore;
    } catch (err) {
      toast("加载片库失败: " + err);
      if (reset) grid.innerHTML = `<div class="empty-tip">加载失败：${esc(err)}</div>`;
    } finally {
      state.browse.loading = false;
    }
  }

  // ---- 榜单 ----
  $("btn-more-rank").addEventListener("click", () => loadRank(false));

  function renderRankTabs() {
    const tabsEl = $("rank-tabs");
    const subsEl = $("rank-subs");
    tabsEl.innerHTML = state.rank.tabs.map((t, i) =>
      `<button class="rank-tab-btn ${i === state.rank.tabIdx ? "active" : ""}" data-i="${i}">${esc(t.name)}</button>`
    ).join("");
    const curTab = state.rank.tabs[state.rank.tabIdx];
    const subs = (curTab && (curTab.subs || curTab.subLists)) || [];
    subsEl.innerHTML = subs.map((s, i) =>
      `<button class="rank-tab-btn ${i === state.rank.subIdx ? "active" : ""}" data-i="${i}">${esc(s.name)}</button>`
    ).join("");

    tabsEl.querySelectorAll(".rank-tab-btn").forEach((b) => {
      b.addEventListener("click", () => {
        state.rank.tabIdx = Number(b.dataset.i);
        state.rank.subIdx = 0;
        renderRankTabs();
        loadRank(true);
      });
    });
    subsEl.querySelectorAll(".rank-tab-btn").forEach((b) => {
      b.addEventListener("click", () => {
        state.rank.subIdx = Number(b.dataset.i);
        renderRankTabs();
        loadRank(true);
      });
    });
  }

  function pickDefaultRankTabIdx(tabs) {
    const allIdx = tabs.findIndex((t) => t.name === "全部");
    if (allIdx >= 0) return allIdx;
    const withSubs = tabs.findIndex((t) => (t.subs || []).length > 0);
    return withSubs >= 0 ? withSubs : 0;
  }

  function renderRankList() {
    const listEl = $("rank-list");
    if (!state.rank.items.length) {
      listEl.innerHTML = `<div class="empty-tip">暂无榜单数据</div>`;
      return;
    }
    listEl.innerHTML = state.rank.items.map((it, idx) => {
      const rankNum = idx + 1;
      const cornerCls = rankNum <= 3 ? `rank-${rankNum}` : "";
      const badges = [];
      if (it.season) badges.push(`<span class="rank-pill tag-new">${esc(it.season)}</span>`);
      if (it.score > 0) badges.push(`<span class="rank-pill score">★ ${it.score.toFixed(1)}分</span>`);
      (it.secondaryInfos || []).slice(0, 3).forEach((s) => {
        if (s) badges.push(`<span class="rank-pill">${esc(s)}</span>`);
      });
      const metaText = it.subTitle || (it.tags || []).join(" · ");
      const epTotal = Math.min(13, it.episodeCnt || 0);
      const epButtons = Array.from({ length: epTotal }, (_, i) =>
        `<button class="rank-ep-btn" data-ep="${i + 1}">${i + 1}</button>`
      ).join("") + (it.episodeCnt > 13 ? `<button class="rank-ep-btn" data-ep="0" title="全部选集">⌄</button>` : "");

      return `
      <article class="rank-item" data-idx="${idx}">
        <div class="rank-cover-wrap" data-open="1">
          <img class="rank-cover" data-cover="${esc(it.cover)}" alt="" />
          <span class="rank-corner ${cornerCls}">${rankNum}</span>
        </div>
        <div class="rank-info">
          <div class="rank-head-line">
            <span class="rank-title" data-open="1">${esc(it.title)}</span>
            ${it.recText ? `<span class="rank-heat">${esc(it.recText)}</span>` : ""}
          </div>
          ${badges.length ? `<div class="rank-badges">${badges.join("")}</div>` : ""}
          ${metaText ? `<div class="rank-meta-line">${esc(metaText)}</div>` : ""}
          ${it.description ? `<div class="rank-desc">${esc(it.description)}</div>` : ""}
          <div class="rank-actions">
            <button class="rank-play-btn" data-ep="1">▶ 播放正片</button>
            ${epButtons}
          </div>
        </div>
      </article>`;
    }).join("");

    listEl.querySelectorAll(".rank-item").forEach((el) => {
      const it = state.rank.items[Number(el.dataset.idx)];
      el.querySelectorAll("[data-open]").forEach((node) => {
        node.addEventListener("click", () => openSeries(it.seriesId, it.title, it.cover, 1));
      });
      el.querySelectorAll("[data-ep]").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const ep = Number(btn.dataset.ep) || 1;
          openSeries(it.seriesId, it.title, it.cover, ep);
        });
      });
    });
    hydrateCovers(listEl);
  }

  async function loadRank(reset) {
    if (state.rank.loading) return;
    const listEl = $("rank-list");
    const curTab = state.rank.tabs[state.rank.tabIdx];
    const curSubs = (curTab && (curTab.subs || curTab.subLists)) || [];
    const curSub = curSubs[state.rank.subIdx];
    const ck = `${curTab ? curTab.id : ""}|${curSub ? curSub.id : ""}`;
    if (reset && state.rank.tabs.length > 0 && pageCache.rank.has(ck)) {
      const hit = pageCache.rank.get(ck);
      state.rank.items = hit.items.slice();
      state.rank.nextOffset = hit.nextOffset;
      state.rank.sessionId = hit.sessionId;
      state.rank.rankVersion = hit.rankVersion;
      state.rank.hasMore = hit.hasMore;
      renderRankList();
      $("btn-more-rank").textContent = "下滑自动加载更多";
      $("btn-more-rank").hidden = !state.rank.hasMore;
      return;
    }
    state.rank.loading = true;
    if (reset) {
      state.rank.items = [];
      state.rank.nextOffset = 0;
      state.rank.sessionId = "";
      $("btn-more-rank").textContent = "加载更多";
      $("btn-more-rank").hidden = true;
      listEl.innerHTML = `<div class="empty-tip">正在加载榜单...</div>`;
    } else {
      $("btn-more-rank").textContent = "正在加载更多...";
      $("btn-more-rank").hidden = false;
    }
    try {
      let page = await invoke("get_rank", {
        selected: curTab ? curTab.id : "",
        sub: curSub ? curSub.id : "",
        offset: state.rank.nextOffset,
        sessionId: state.rank.sessionId,
        rankVersion: state.rank.rankVersion,
      });

      // 首次初始化 tabs：自动切到「全部 -> 热播榜」拉取最新实时榜单（避免落在年度榜）
      if (page.tabs && page.tabs.length && state.rank.tabs.length === 0) {
        state.rank.tabs = page.tabs;
        state.rank.tabIdx = pickDefaultRankTabIdx(page.tabs);
        state.rank.subIdx = 0;
        renderRankTabs();
        const defTab = state.rank.tabs[state.rank.tabIdx];
        const defSub = (defTab && (defTab.subs || []))[0];
        if (defTab && defSub) {
          page = await invoke("get_rank", {
            selected: defTab.id,
            sub: defSub.id,
            offset: 0,
            sessionId: "",
            rankVersion: page.rankVersion || "",
          });
        }
      }

      state.rank.items = reset ? (page.items || []) : state.rank.items.concat(page.items || []);
      state.rank.nextOffset = page.nextOffset || 0;
      state.rank.sessionId = page.sessionId || state.rank.sessionId;
      state.rank.rankVersion = page.rankVersion || state.rank.rankVersion;
      state.rank.hasMore = Boolean(page.hasMore);

      const finalTab = state.rank.tabs[state.rank.tabIdx];
      const finalSub = finalTab && (finalTab.subs || [])[state.rank.subIdx];
      const savedKey = `${finalTab ? finalTab.id : ""}|${finalSub ? finalSub.id : ""}`;
      pageCache.rank.set(savedKey, {
        items: state.rank.items.slice(),
        nextOffset: state.rank.nextOffset,
        sessionId: state.rank.sessionId,
        rankVersion: state.rank.rankVersion,
        hasMore: state.rank.hasMore,
      });
      renderRankList();
      $("btn-more-rank").textContent = "下滑自动加载更多";
      $("btn-more-rank").hidden = !state.rank.hasMore;
    } catch (err) {
      toast("加载榜单失败: " + err);
      if (reset) listEl.innerHTML = `<div class="empty-tip">加载失败：${esc(err)}</div>`;
    } finally {
      state.rank.loading = false;
    }
  }

  // ---- 搜索 ----
  $("search-form").addEventListener("submit", (e) => {
    e.preventDefault();
    const q = $("search-input").value.trim();
    if (!q) return;
    state.search.query = q;
    loadSearch(true);
  });
  $("btn-more-search").addEventListener("click", () => loadSearch(false));

  async function loadSearch(reset) {
    if (state.search.loading || !state.search.query) return;
    state.search.loading = true;
    const grid = $("search-grid");
    if (reset) {
      state.search.items = [];
      state.search.nextOffset = 0;
      state.search.searchId = "";
      grid.innerHTML = `<div class="empty-tip">搜索中...</div>`;
    } else {
      $("btn-more-search").textContent = "正在加载更多...";
      $("btn-more-search").hidden = false;
    }
    try {
      const page = await invoke("search_series", {
        query: state.search.query,
        offset: state.search.nextOffset,
        searchId: state.search.searchId,
      });
      state.search.items = reset ? (page.items || []) : state.search.items.concat(page.items || []);
      state.search.nextOffset = page.nextOffset || 0;
      state.search.searchId = page.searchId || state.search.searchId;
      state.search.hasMore = Boolean(page.hasMore);
      renderCardGrid(grid, state.search.items, (it) => openSeries(it.seriesId, it.title, it.cover, 1));
      $("btn-more-search").textContent = "下滑自动加载更多";
      $("btn-more-search").hidden = !state.search.hasMore;
    } catch (err) {
      toast("搜索失败: " + err);
    } finally {
      state.search.loading = false;
    }
  }

  // ---- 剧场（手机端 1:1 复刻原版红果「剧场」快捷导航 + 续播卡） ----
  const theaterSearchBar = $("theater-search-bar");
  if (theaterSearchBar) {
    theaterSearchBar.addEventListener("click", () => {
      switchTab("search");
      setTimeout(() => $("search-input")?.focus(), 100);
    });
  }

  const theaterCats = $("theater-cats");
  if (theaterCats) {
    theaterCats.addEventListener("click", (e) => {
      const btn = e.target.closest(".theater-cat");
      if (!btn) return;
      theaterCats.querySelectorAll(".theater-cat").forEach((c) => c.classList.toggle("active", c === btn));
      const cat = btn.dataset.tcat;
      if (cat === "all") {
        state.browse.filters = {};
      } else if (cat === "short_play" || cat === "comic_play") {
        state.browse.filters = { genre: cat };
      } else if (cat === "hot") {
        state.browse.filters = { sort: "hot_score" };
      } else if (cat === "new") {
        state.browse.filters = { sort: "latest" };
      }
      renderBrowsePanel();
      loadBrowse(true);
    });
  }

  const theaterShortcuts = $("theater-shortcuts");
  if (theaterShortcuts) {
    theaterShortcuts.addEventListener("click", (e) => {
      const btn = e.target.closest(".theater-sc-btn");
      if (!btn) return;
      const sc = btn.dataset.sc;
      if (sc === "filter") {
        $("theater-filter-panel")?.classList.toggle("open");
      } else if (sc === "rank") {
        switchTab("rank");
      } else if (sc === "new") {
        state.browse.filters = { sort: "latest" };
        loadBrowse(true);
      } else if (sc === "collect") {
        state.browse.filters = { sort: "hot_collect" };
        loadBrowse(true);
      }
    });
  }

  async function refreshTheaterResume() {
    const card = $("theater-resume-card");
    if (!card) return;
    try {
      const hist = await invoke("list_history");
      const latest = hist && hist[0];
      if (!latest || !latest.seriesId) {
        card.hidden = true;
        return;
      }
      $("theater-resume-title").textContent = latest.title || "最近观看";
      const epTxt = latest.totalEpisodes
        ? `已看到${latest.episode || 1}/${latest.totalEpisodes}集`
        : `已看到第${latest.episode || 1}集`;
      $("theater-resume-sub").textContent = epTxt;
      if (latest.cover) {
        resolveCoverUrl(latest.cover).then((u) => {
          if (u) $("theater-resume-cover").src = u;
        });
      }
      $("theater-resume-btn").onclick = () => {
        openSeries(latest.seriesId, latest.title, latest.cover, latest.episode || 1);
      };
      card.hidden = false;
    } catch {
      card.hidden = true;
    }
  }

  // ---- 我的（历史 / 收藏 + 全部/已看完/未看完筛选） ----
  let libSubFilter = "all";

  const libSearchBtn = $("lib-btn-search");
  if (libSearchBtn) {
    libSearchBtn.addEventListener("click", () => {
      switchTab("search");
      setTimeout(() => $("search-input")?.focus(), 100);
    });
  }

  const libSubFilters = $("lib-subfilters");
  if (libSubFilters) {
    libSubFilters.addEventListener("click", (e) => {
      const btn = e.target.closest(".lib-sub-chip");
      if (!btn) return;
      libSubFilter = btn.dataset.lf || "all";
      libSubFilters.querySelectorAll(".lib-sub-chip").forEach((c) => c.classList.toggle("active", c === btn));
      renderLibrary();
    });
  }

  $("library-tabs").addEventListener("click", (e) => {
    const btn = e.target.closest(".chip");
    if (!btn) return;
    state.library.mode = btn.dataset.lib;
    $("library-tabs").querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c === btn));
    if (libSubFilters) libSubFilters.hidden = state.library.mode !== "history";
    renderLibrary();
  });

  async function loadLibrary() {
    try {
      const [hist, favs] = await Promise.all([invoke("list_history"), invoke("list_favorites")]);
      state.library.history = hist || [];
      state.library.favorites = favs || [];
      renderLibrary();
    } catch (err) {
      toast("读取本地片单失败: " + err);
    }
  }

  function renderLibrary() {
    const grid = $("library-grid");
    if (state.library.mode === "history") {
      let list = state.library.history.slice();
      if (libSubFilter === "done") {
        list = list.filter((it) => it.totalEpisodes > 0 && (it.episode || 0) >= it.totalEpisodes);
      } else if (libSubFilter === "watching") {
        list = list.filter((it) => !it.totalEpisodes || (it.episode || 0) < it.totalEpisodes);
      }
      renderCardGrid(grid, list, (it) => openSeries(it.seriesId, it.title, it.cover, it.episode || 1));
    } else {
      renderCardGrid(grid, state.library.favorites, (it) => openSeries(it.seriesId, it.title, it.cover, 1));
    }
  }

  // ---- 播放与选集（影院定制播放器 + 剧集档案 + 热评卡片 + 相关作品海报墙） ----
  const videoEl = $("video-el");
  const statusEl = $("video-status");
  const playerBg = $("player-bg");
  const playerPlayIndicator = $("player-play-indicator");
  const playerBtnPlay = $("btn-player-play");
  const playerProgressFill = $("player-progress-fill");
  const playerTime = $("player-time");
  const videoStageEl = $("video-stage");

  function syncPlayerLabels(actualDef) {
    const qVal = state.player.quality;
    $("player-quality-label").textContent = qVal ? `${qVal}P` : (actualDef ? `${actualDef}P` : "智能");
    $("player-rate-label").textContent = state.player.rate === 1 ? "倍速" : `${state.player.rate}x`;
  }

  function togglePlayerPlay() {
    if (!videoEl.src) return;
    if (videoEl.paused) videoEl.play().catch(() => {});
    else videoEl.pause();
  }

  $("sel-rate").value = String(state.player.rate);
  $("sel-quality").value = state.player.quality;
  syncPlayerLabels(0);

  videoEl.addEventListener("click", togglePlayerPlay);
  playerBtnPlay.addEventListener("click", togglePlayerPlay);
  videoEl.addEventListener("play", () => {
    playerBtnPlay.textContent = "❚❚";
    playerPlayIndicator.hidden = true;
  });
  videoEl.addEventListener("pause", () => {
    playerBtnPlay.textContent = "▶";
    if (videoEl.src) playerPlayIndicator.hidden = false;
  });

  const playerProgressWrap = $("player-progress-wrap");
  const playerSeekToast = $("player-seek-toast");
  bindSeekBar(playerProgressWrap, videoEl, playerProgressFill, playerTime, playerSeekToast);

  $("btn-player-mute").addEventListener("click", () => {
    videoEl.muted = !videoEl.muted;
    $("player-vol-on").hidden = videoEl.muted;
    $("player-vol-off").hidden = !videoEl.muted;
  });

  $("btn-player-fullscreen").addEventListener("click", () => {
    if (document.fullscreenElement) {
      document.exitFullscreen().catch(() => {});
    } else if (videoStageEl.requestFullscreen) {
      videoStageEl.requestFullscreen().catch(() => {});
    }
  });

  $("btn-close-player").addEventListener("click", closePlayer);
  $("btn-prev-ep").addEventListener("click", () => playEpisodeAt(state.player.epIndex - 1));
  $("btn-next-ep").addEventListener("click", () => playEpisodeAt(state.player.epIndex + 1));

  $("sel-rate").addEventListener("change", (e) => {
    state.player.rate = Number(e.target.value) || 1;
    localStorage.setItem("hg:rate", String(state.player.rate));
    videoEl.playbackRate = state.player.rate;
    syncPlayerLabels(0);
  });

  $("sel-quality").addEventListener("change", (e) => {
    state.player.quality = e.target.value;
    localStorage.setItem("hg:quality", state.player.quality);
    syncPlayerLabels(0);
    playEpisodeAt(state.player.epIndex, videoEl.currentTime || 0);
  });

  $("chk-autonext").addEventListener("change", (e) => {
    state.player.autoNext = e.target.checked;
  });

  $("btn-fav").addEventListener("click", async () => {
    if (!state.player.seriesId) return;
    try {
      const added = await invoke("toggle_favorite", {
        item: {
          seriesId: state.player.seriesId,
          title: state.player.title,
          cover: state.player.cover,
          totalEpisodes: state.player.episodes.length,
          addedAt: Date.now(),
        },
      });
      $("btn-fav").textContent = added ? "★ 已收藏" : "☆ 收藏";
      invoke("sync_collect", { seriesId: state.player.seriesId, collect: Boolean(added) }).catch(() => {});
      toast(added ? "已加入收藏" : "已取消收藏");
    } catch (err) {
      toast("收藏操作失败: " + err);
    }
  });

  videoEl.addEventListener("ended", () => {
    if (state.player.autoNext && state.player.epIndex + 1 < state.player.episodes.length) {
      playEpisodeAt(state.player.epIndex + 1);
    }
  });

  let lastSaveAt = 0;
  videoEl.addEventListener("timeupdate", () => {
    const cur = videoEl.currentTime || 0;
    const dur = videoEl.duration || 0;
    if (playerProgressWrap.dataset.dragging !== "1") {
      playerTime.textContent = `${fmtSec(cur)} / ${fmtSec(dur)}`;
      playerProgressFill.style.width = dur > 0 ? `${Math.min(100, (cur / dur) * 100)}%` : "0%";
    }

    const now = Date.now();
    if (now - lastSaveAt < 5000 || !state.player.seriesId) return;
    lastSaveAt = now;
    const ep = state.player.episodes[state.player.epIndex];
    if (!ep) return;
    invoke("save_history", {
      item: {
        seriesId: state.player.seriesId,
        title: state.player.title,
        cover: state.player.cover,
        episode: ep.vidIndex || state.player.epIndex + 1,
        vid: ep.vid || "",
        totalEpisodes: state.player.episodes.length,
        positionSec: cur,
        durationSec: dur,
        updatedAt: now,
      },
    }).catch(() => {});
  });

  function parseChineseNum(s) {
    if (!s) return 0;
    if (/^\d+$/.test(s)) return Number(s);
    const map = { 零: 0, 一: 1, 二: 2, 两: 2, 三: 3, 四: 4, 五: 5, 六: 6, 七: 7, 八: 8, 九: 9 };
    if (s === "十") return 10;
    if (s.includes("十")) {
      const [a, b] = s.split("十");
      const tens = a ? (map[a] || 0) : 1;
      const ones = b ? (map[b] || 0) : 0;
      return tens * 10 + ones;
    }
    return map[s] || 0;
  }

  function extractSeasonNum(text) {
    const s = String(text || "");
    const m = s.match(/第([0-9零一二两三四五六七八九十]+)[季部]/);
    if (m) return parseChineseNum(m[1]);
    const m2 = s.match(/(\d+)$/);
    if (m2) return Number(m2[1]);
    return 0;
  }

  function extractBaseSeriesTitle(title) {
    return String(title || "")
      .replace(/[：:·\-\s]*第[0-9零一二两三四五六七八九十]+[季部].*$/, "")
      .replace(/[：:·\-\s]*\d+$/, "")
      .trim();
  }

  function seasonShortLabel(item, baseTitle) {
    const tag = (item.tag || "").trim();
    if (/^第.+[季部]$/.test(tag)) return tag;
    const m = String(item.title || "").match(/第[0-9零一二两三四五六七八九十]+[季部]/);
    if (m) return m[0];
    const t = String(item.title || "");
    if (baseTitle && t.startsWith(baseTitle)) {
      const rest = t.slice(baseTitle.length).replace(/^[：:·\-\s]+/, "");
      if (rest) return rest;
    }
    return t || "相关季";
  }

  async function loadPlayerReviews(seriesId) {
    const sec = $("player-reviews-section");
    const grid = $("player-reviews-grid");
    sec.hidden = true;
    grid.innerHTML = "";
    try {
      const rev = await invoke("get_series_reviews", { seriesId, cursor: "" });
      if (state.player.seriesId !== seriesId || !rev) return;
      if (rev.score) {
        const badges = $("detail-hero-badges");
        if (badges && !badges.querySelector(".score")) {
          badges.insertAdjacentHTML("afterbegin", `<span class="rank-pill score">★ 评分 ${esc(rev.score)}</span>`);
        }
      }
      const list = (rev.items || []).slice(0, 8);
      if (!list.length) return;
      const total = rev.total || list.length;
      $("player-reviews-title").textContent = `热评 · ${total}`;
      grid.innerHTML = list.map((c) => {
        const dt = c.createTime ? new Date(c.createTime) : null;
        const dateStr = dt ? `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, "0")}-${String(dt.getDate()).padStart(2, "0")}` : "";
        const starCnt = c.score ? Math.max(1, Math.min(5, Math.round(Number(c.score) / 2))) : 0;
        const stars = starCnt ? `<span class="review-stars">${"★".repeat(starCnt)}${"☆".repeat(5 - starCnt)}</span>` : "";
        return `
          <article class="review-card">
            <div>
              <div class="review-date">${esc(dateStr)}</div>
              <div class="review-text">${esc(c.text)}</div>
            </div>
            <div class="review-foot">
              <div class="review-author">
                <img class="review-avatar" data-cover="${esc(c.avatar || "")}" alt="" />
                <span class="review-author-name">${esc(c.userName || "观众")}</span>
                ${stars}
              </div>
              <span>♡ ${fmtCount(c.diggCount, "0")}</span>
            </div>
          </article>`;
      }).join("");
      hydrateCovers(grid);
      sec.hidden = false;
    } catch {}
  }

  async function loadSeriesRelated(seriesId, title, cover, seasonTag) {
    const sec = $("player-related-section");
    const grid = $("player-related-grid");
    sec.hidden = true;
    grid.innerHTML = "";

    const baseTitle = extractBaseSeriesTitle(title);
    const merged = new Map();
    const put = (item, priority = 1) => {
      if (!item || !item.seriesId) return;
      const sid = String(item.seriesId);
      if (!merged.has(sid)) {
        merged.set(sid, {
          seriesId: sid,
          title: item.title || "",
          cover: item.cover || "",
          tag: item.tag || item.season || "",
          episodeCnt: Number(item.episodeCnt || 0),
          priority,
        });
      }
    };

    try {
      const rel = await invoke("get_related_series", { seriesId }).catch(() => null);
      if (state.player.seriesId !== seriesId) return;
      const works = (rel && rel.works) || [];
      const guess = (rel && rel.guess) || [];
      works.forEach((w) => put(w, 0));

      // 同名多季自动补齐（如《持械入宋：第一季～第十一季》）
      const looksMultiSeason = extractSeasonNum(title) > 0 || works.length > 0;
      if (looksMultiSeason && baseTitle.length >= 2) {
        const sr = await invoke("search_series", { query: baseTitle, offset: 0, searchId: "" }).catch(() => null);
        if (state.player.seriesId !== seriesId) return;
        for (const it of (sr && sr.items) || []) {
          if (it.seriesId && it.title && it.title.includes(baseTitle)) {
            put({ seriesId: it.seriesId, title: it.title, cover: it.cover, tag: "", episodeCnt: it.episodeCnt }, 0);
          }
        }
      }

      guess.forEach((g) => put(g, 2));
      if (merged.size === 0) return;

      const items = Array.from(merged.values());
      items.sort((a, b) => {
        if (a.priority !== b.priority) return a.priority - b.priority;
        const na = extractSeasonNum(a.tag || a.title);
        const nb = extractSeasonNum(b.tag || b.title);
        if (na > 0 && nb > 0 && na !== nb) return na - nb;
        return 0;
      });

      $("player-related-title").textContent = "相关作品";
      grid.innerHTML = items.slice(0, 18).map((s, idx) => {
        const isCur = s.seriesId === seriesId;
        const badge = isCur ? "当前在看" : (s.tag || (extractSeasonNum(s.title) > 0 ? seasonShortLabel(s, baseTitle) : ""));
        const epText = s.episodeCnt ? `共${s.episodeCnt}集` : "";
        return `
          <article class="related-card ${isCur ? "current" : ""}" data-ridx="${idx}" title="${esc(s.title)}">
            <div class="related-cover-wrap">
              <img data-cover="${esc(s.cover)}" alt="" />
              ${badge ? `<span class="cover-badge">${esc(badge)}</span>` : ""}
              ${epText ? `<span class="cover-ep">${esc(epText)}</span>` : ""}
            </div>
            <div class="related-title">${esc(s.title)}</div>
          </article>`;
      }).join("");

      grid.querySelectorAll(".related-card").forEach((el) => {
        el.addEventListener("click", () => {
          const target = items[Number(el.dataset.ridx)];
          if (!target || target.seriesId === state.player.seriesId) return;
          openSeries(target.seriesId, target.title, target.cover, 1);
        });
      });
      hydrateCovers(grid);
      sec.hidden = false;
    } catch {}
  }

  // ---- 独立剧集详情页（点击剧名进入，1:1 复刻原版红果详情页） ----
  const ddState = {
    open: false,
    seriesId: "",
    title: "",
    cover: "",
    startEp: 1,
    totalEpisodes: 0,
    isFav: false,
  };

  function closeDramaDetail(resumeFeed = true) {
    ddState.open = false;
    $("drama-detail-overlay").hidden = true;
    if (resumeFeed && state.tab === "discover" && !state.player.open && feedVideo.src) {
      feedVideo.play().catch(() => {});
    }
  }

  $("dd-btn-back").addEventListener("click", () => closeDramaDetail(true));

  $("dd-btn-share").addEventListener("click", async () => {
    if (!ddState.seriesId) return;
    const text = `《${ddState.title}》（红果短剧 ID: ${ddState.seriesId}）`;
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        toast("已复制剧集信息，可粘贴分享");
        return;
      }
    } catch {}
    toast(text);
  });

  $("dd-scroll").addEventListener("scroll", () => {
    const st = $("dd-scroll").scrollTop;
    $("dd-sticky-title").classList.toggle("show", st > 90);
  }, { passive: true });

  $("dd-intro-toggle").addEventListener("click", () => {
    const el = $("dd-intro");
    const collapsed = el.classList.toggle("collapsed");
    $("dd-intro-toggle").textContent = collapsed ? "展开" : "收起";
  });

  $("dd-btn-all-reviews").addEventListener("click", () => {
    if (!ddState.seriesId) return;
    state.comments.open = true;
    state.comments.mode = "series";
    state.comments.seriesId = ddState.seriesId;
    state.comments.vid = "";
    $("comment-tabs").querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c.dataset.cmode === "series"));
    $("comment-drawer").hidden = false;
    loadComments(true);
  });

  $("dd-btn-fav").addEventListener("click", async () => {
    if (!ddState.seriesId) return;
    try {
      const added = await invoke("toggle_favorite", {
        item: {
          seriesId: ddState.seriesId,
          title: ddState.title,
          cover: ddState.cover,
          totalEpisodes: ddState.totalEpisodes || 0,
          addedAt: Date.now(),
        },
      });
      ddState.isFav = Boolean(added);
      if (added) state.discover.favSet.add(ddState.seriesId);
      else state.discover.favSet.delete(ddState.seriesId);
      refreshFeedFavBtn();
      $("dd-btn-fav").classList.toggle("active", ddState.isFav);
      $("dd-btn-fav").textContent = ddState.isFav ? "★ 已收藏" : "☆ 收藏";
      invoke("sync_collect", { seriesId: ddState.seriesId, collect: ddState.isFav }).catch(() => {});
      toast(ddState.isFav ? "已加入收藏" : "已取消收藏");
    } catch (err) {
      toast("收藏操作失败: " + err);
    }
  });

  // ---- 底部半屏↔全屏可上滑弹性选集抽屉（1:1 复刻原版红果选集体验） ----
  const epSheetMask = $("episode-sheet");
  const epSheetPanel = $("ep-sheet-panel");
  const epSheetDragZone = $("ep-sheet-drag-zone");
  const epSheetState = {
    open: false,
    expanded: false,
    tab: "episodes",
    chunkIdx: 0,
    relatedLoadedFor: "",
    closeTimer: null,
  };

  function setEpSheetExpanded(flag) {
    epSheetState.expanded = Boolean(flag);
    epSheetPanel.style.height = "";
    epSheetPanel.style.transform = "";
    epSheetPanel.classList.toggle("expanded", epSheetState.expanded);
  }

  function closeEpisodeSheet() {
    if (!epSheetState.open) return;
    epSheetState.open = false;
    epSheetPanel.classList.remove("dragging");
    epSheetPanel.style.height = "";
    epSheetPanel.style.transform = "";
    epSheetMask.classList.remove("open");
    clearTimeout(epSheetState.closeTimer);
    epSheetState.closeTimer = setTimeout(() => {
      if (!epSheetState.open) {
        epSheetMask.hidden = true;
        epSheetPanel.classList.remove("expanded");
        epSheetState.expanded = false;
      }
    }, 280);
  }

  $("btn-close-ep-sheet").addEventListener("click", () => {
    if (epSheetState.expanded) setEpSheetExpanded(false);
    else closeEpisodeSheet();
  });

  epSheetMask.addEventListener("click", (e) => {
    if (e.target === epSheetMask) closeEpisodeSheet();
  });

  $("ep-sheet-hero").addEventListener("click", () => {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    const curEpNum = (state.discover.currentDetail?.episodes?.[state.discover.currentEpIndex]?.vidIndex) || (state.discover.currentEpIndex + 1) || 1;
    closeEpisodeSheet();
    feedVideo.pause();
    openDramaDetail(it.seriesId, it.title, it.cover, curEpNum);
  });

  $("ep-sheet-tabs").addEventListener("click", (e) => {
    const btn = e.target.closest(".ep-tab-btn");
    if (!btn) return;
    epSheetState.tab = btn.dataset.eptab || "episodes";
    $("ep-sheet-tabs").querySelectorAll(".ep-tab-btn").forEach((b) => b.classList.toggle("active", b === btn));
    $("ep-pane-episodes").hidden = epSheetState.tab !== "episodes";
    $("ep-pane-intro").hidden = epSheetState.tab !== "intro";
    $("ep-pane-series").hidden = epSheetState.tab !== "series";
    if (epSheetState.tab === "series" || epSheetState.tab === "intro") loadEpSheetRelated();
  });

  $("ep-sheet-btn-fav").addEventListener("click", async () => {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    try {
      const added = await invoke("toggle_favorite", {
        item: {
          seriesId: it.seriesId,
          title: it.title,
          cover: it.cover,
          totalEpisodes: (state.discover.currentDetail?.episodes?.length) || it.episodeCnt || 0,
          addedAt: Date.now(),
        },
      });
      if (added) state.discover.favSet.add(it.seriesId);
      else state.discover.favSet.delete(it.seriesId);
      refreshFeedFavBtn();
      syncEpSheetFavBtn();
      invoke("sync_collect", { seriesId: it.seriesId, collect: Boolean(added) }).catch(() => {});
      toast(added ? "已加入收藏" : "已取消收藏");
    } catch (err) {
      toast("收藏失败: " + err);
    }
  });

  function syncEpSheetFavBtn() {
    const it = state.discover.items[state.discover.currentIdx];
    const faved = Boolean(it && state.discover.favSet.has(it.seriesId));
    const btn = $("ep-sheet-btn-fav");
    if (!btn) return;
    btn.classList.toggle("active", faved);
    btn.textContent = faved ? "★ 已收藏" : "☆ 收藏";
  }

  // 选集抽屉跟手上下拖拽（半屏上滑→全屏，全屏下滑→半屏，半屏下滑→关闭）
  (() => {
    let dragging = false;
    let startY = 0;
    let startH = 0;
    let startAt = 0;
    let lastDy = 0;

    const onStart = (clientY, target) => {
      if (!epSheetState.open) return;
      if (target && target.closest && target.closest("button")) return;
      dragging = true;
      startY = clientY;
      startH = epSheetPanel.getBoundingClientRect().height;
      startAt = performance.now();
      lastDy = 0;
      epSheetPanel.classList.add("dragging");
    };

    const onMove = (clientY, ev) => {
      if (!dragging) return;
      const dy = clientY - startY;
      lastDy = dy;
      if (Math.abs(dy) > 4 && ev && ev.cancelable) ev.preventDefault();
      const vh = window.innerHeight || 844;
      const halfH = vh * 0.62;

      if (!epSheetState.expanded && dy > 0) {
        // 半屏向下拖：跟手下移准备关闭
        epSheetPanel.style.height = `${halfH}px`;
        epSheetPanel.style.transform = `translate3d(0, ${dy}px, 0)`;
      } else {
        // 半屏上拖或全屏下拖：实时拉伸抽屉高度
        const nextH = Math.max(halfH * 0.6, Math.min(vh, startH - dy));
        epSheetPanel.style.transform = "translate3d(0, 0, 0)";
        epSheetPanel.style.height = `${nextH}px`;
      }
    };

    const onEnd = () => {
      if (!dragging) return;
      dragging = false;
      epSheetPanel.classList.remove("dragging");
      const dt = Math.max(16, performance.now() - startAt);
      const vy = lastDy / dt; // px/ms

      if (!epSheetState.expanded) {
        if (lastDy < -55 || vy < -0.4) {
          setEpSheetExpanded(true);
        } else if (lastDy > 95 || vy > 0.55) {
          closeEpisodeSheet();
        } else {
          setEpSheetExpanded(false);
        }
      } else {
        if (lastDy > 260 || vy > 0.9) {
          closeEpisodeSheet();
        } else if (lastDy > 65 || vy > 0.35) {
          setEpSheetExpanded(false);
        } else {
          setEpSheetExpanded(true);
        }
      }
    };

    let activePid = null;
    let captured = false;

    epSheetDragZone.addEventListener("pointerdown", (e) => {
      if (e.button !== undefined && e.button !== 0 && e.pointerType === "mouse") return;
      if (e.target && e.target.closest && e.target.closest("button, #ep-sheet-tabs")) return;
      activePid = e.pointerId;
      captured = false;
      onStart(e.clientY, e.target);
    });
    epSheetDragZone.addEventListener("pointermove", (e) => {
      if (!dragging) return;
      if (!captured && activePid !== null && Math.abs(e.clientY - startY) > 6) {
        captured = true;
        try { epSheetDragZone.setPointerCapture(activePid); } catch {}
      }
      onMove(e.clientY, e);
    });
    epSheetDragZone.addEventListener("pointerup", () => {
      activePid = null;
      captured = false;
      onEnd();
    });
    epSheetDragZone.addEventListener("pointercancel", () => {
      activePid = null;
      captured = false;
      onEnd();
    });
  })();

  function renderEpRecGrid(container, list) {
    if (!container) return;
    if (!list || !list.length) {
      container.innerHTML = `<div class="empty-tip" style="grid-column:1/-1;color:#9ca3af">暂无推荐</div>`;
      return;
    }
    container.innerHTML = list.slice(0, 12).map((g, i) => `
      <article class="ep-rec-card" data-ri="${i}">
        <div class="ep-rec-cover-wrap">
          <img data-cover="${esc(g.cover || "")}" alt="" />
          ${g.heatText || g.tag ? `<span class="ep-rec-heat">${esc(g.heatText || g.tag)}</span>` : ""}
        </div>
        <div class="ep-rec-title">${esc(g.title || "")}</div>
        <div class="ep-rec-sub">${esc(g.sub || (g.tags && g.tags.slice(0, 2).join(" · ")) || g.tag || "热播短剧")}</div>
      </article>`).join("");
    container.querySelectorAll(".ep-rec-card").forEach((el) => {
      el.addEventListener("click", () => {
        const target = list[Number(el.dataset.ri)];
        if (!target || !target.seriesId) return;
        closeEpisodeSheet();
        playSeriesFullscreen(target.seriesId, target.title, target.cover, 1, state.discover.returnTab || "discover");
      });
    });
    hydrateCovers(container);
  }

  async function loadEpSheetRelated() {
    const it = state.discover.items[state.discover.currentIdx];
    const seasonBox = $("ep-sheet-seasons");
    const introRecGrid = $("ep-intro-rec-grid");
    const seriesRecGrid = $("ep-series-rec-grid");
    if (!it || !seasonBox) return;
    if (epSheetState.relatedLoadedFor === it.seriesId) return;
    epSheetState.relatedLoadedFor = it.seriesId;

    seasonBox.innerHTML = `<div class="empty-tip" style="color:#9ca3af;padding:12px 0">正在加载系列剧...</div>`;
    if (introRecGrid) introRecGrid.innerHTML = `<div class="empty-tip" style="grid-column:1/-1;color:#9ca3af">正在加载推荐...</div>`;
    if (seriesRecGrid) seriesRecGrid.innerHTML = `<div class="empty-tip" style="grid-column:1/-1;color:#9ca3af">正在加载推荐...</div>`;

    try {
      const baseTitle = extractBaseSeriesTitle(it.title || "");
      const rel = await invoke("get_related_series", { seriesId: it.seriesId }).catch(() => null);
      if (state.discover.items[state.discover.currentIdx]?.seriesId !== it.seriesId) return;

      // 1. 系列剧（同 IP / 多季）合并去重
      const worksMap = new Map();
      const putWork = (w) => {
        if (!w || !w.seriesId) return;
        const sid = String(w.seriesId);
        if (!worksMap.has(sid)) {
          worksMap.set(sid, {
            seriesId: sid,
            title: w.title || "",
            cover: w.cover || "",
            tag: w.tag || w.season || "",
            episodeCnt: Number(w.episodeCnt || 0),
          });
        }
      };
      ((rel && rel.works) || []).forEach(putWork);

      if (baseTitle.length >= 2 && (extractSeasonNum(it.title) > 0 || worksMap.size > 0)) {
        const sr = await invoke("search_series", { query: baseTitle, offset: 0, searchId: "" }).catch(() => null);
        if (state.discover.items[state.discover.currentIdx]?.seriesId !== it.seriesId) return;
        for (const s of (sr && sr.items) || []) {
          if (s.seriesId && s.title && s.title.includes(baseTitle)) {
            putWork({ seriesId: s.seriesId, title: s.title, cover: s.cover, tag: "", episodeCnt: s.episodeCnt });
          }
        }
      }

      const seasons = Array.from(worksMap.values()).filter((w) => w.seriesId !== String(it.seriesId));
      seasons.sort((a, b) => {
        const na = extractSeasonNum(a.tag || a.title);
        const nb = extractSeasonNum(b.tag || b.title);
        if (na > 0 && nb > 0 && na !== nb) return na - nb;
        return 0;
      });

      if (!seasons.length) {
        seasonBox.innerHTML = `<div class="ep-season-card"><div class="ep-season-info"><div class="ep-season-sub">本剧暂无其他分季，看看下面更多好剧推荐吧</div></div></div>`;
      } else {
        seasonBox.innerHTML = seasons.slice(0, 8).map((s, i) => {
          const sTag = s.tag || (extractSeasonNum(s.title) > 0 ? seasonShortLabel(s, baseTitle) : "同系列");
          const epTxt = s.episodeCnt ? ` · 全${s.episodeCnt}集` : "";
          return `
            <article class="ep-season-card" data-sidx="${i}">
              <img class="ep-season-cover" data-cover="${esc(s.cover || "")}" alt="" />
              <div class="ep-season-info">
                <div class="ep-season-title">${esc(s.title)}</div>
                <div class="ep-season-sub"><span class="accent">${esc(sTag)}</span>${esc(epTxt)}</div>
              </div>
              <button type="button" class="ep-season-act">去观看</button>
            </article>`;
        }).join("");
        seasonBox.querySelectorAll(".ep-season-card").forEach((el) => {
          el.addEventListener("click", () => {
            const target = seasons[Number(el.dataset.sidx)];
            if (!target) return;
            closeEpisodeSheet();
            playSeriesFullscreen(target.seriesId, target.title, target.cover, 1, state.discover.returnTab || "discover");
          });
        });
        hydrateCovers(seasonBox);
      }

      // 2. 更多好剧推荐（优先用官方 guess，不够则用推荐流未看热门补足）
      let recs = ((rel && rel.guess) || []).filter((g) => g && g.seriesId && String(g.seriesId) !== String(it.seriesId));
      if (recs.length < 6) {
        const extra = state.discover.items.filter((x) => x && x.seriesId && String(x.seriesId) !== String(it.seriesId));
        const exist = new Set(recs.map((r) => String(r.seriesId)));
        for (const x of extra) {
          if (!exist.has(String(x.seriesId))) {
            exist.add(String(x.seriesId));
            recs.push({
              seriesId: x.seriesId,
              title: x.title,
              cover: x.cover,
              heatText: x.heatText || "",
              tags: x.tags || [],
              tag: (x.tags && x.tags[0]) || "",
            });
          }
        }
      }
      renderEpRecGrid(introRecGrid, recs);
      renderEpRecGrid(seriesRecGrid, recs);
    } catch {
      seasonBox.innerHTML = `<div class="empty-tip" style="color:#9ca3af">加载失败</div>`;
    }
  }

  function renderEpisodeSheet() {
    const it = state.discover.items[state.discover.currentIdx];
    const detail = state.discover.currentDetail;
    const meta = (detail && detail.meta) || {};
    const eps = (detail && detail.episodes) || [];

    $("ep-sheet-title").textContent = (meta.title || (it && it.title)) || "选集";
    const seasonPrefix = meta.season ? `${meta.season} · ` : "";
    $("ep-sheet-sub").textContent = eps.length ? `${seasonPrefix}全${eps.length}集` : "正在加载选集...";
    syncEpSheetFavBtn();

    const coverRaw = meta.cover || (it && it.cover) || "";
    if (coverRaw) {
      resolveCoverUrl(coverRaw).then((u) => {
        if (u) $("ep-sheet-cover").src = u;
      });
    }

    // 同步简介 Tab 内容（完整简介 + 可点击标签胶囊）
    const tagsEl = $("ep-sheet-tags");
    tagsEl.innerHTML = (meta.tags || (it && it.tags) || [])
      .slice(0, 8)
      .map((t) => `<button type="button" class="ep-sheet-tag" data-etag="${esc(t)}">${esc(t)} ›</button>`)
      .join("");
    tagsEl.querySelectorAll(".ep-sheet-tag").forEach((b) => {
      b.addEventListener("click", () => {
        const kw = b.dataset.etag;
        if (!kw) return;
        closeEpisodeSheet();
        switchTab("search");
        $("search-input").value = kw;
        doSearch(true);
      });
    });
    $("ep-sheet-intro-text").textContent = (meta.intro || "暂无剧情简介").trim();

    const chunksEl = $("ep-sheet-chunks");
    const gridEl = $("ep-sheet-grid");
    if (!eps.length) {
      chunksEl.innerHTML = "";
      gridEl.innerHTML = `<div class="empty-tip" style="grid-column:1/-1;color:#8c93a0">正在获取剧集目录...</div>`;
      return;
    }

    const total = eps.length;
    const chunkSize = 30;
    const chunkCount = Math.ceil(total / chunkSize);
    if (epSheetState.chunkIdx >= chunkCount) epSheetState.chunkIdx = 0;

    chunksEl.innerHTML = Array.from({ length: chunkCount }, (_, i) => {
      const a = i * chunkSize + 1;
      const b = Math.min(total, (i + 1) * chunkSize);
      return `<button class="ep-chunk-tab ${i === epSheetState.chunkIdx ? "active" : ""}" data-sc="${i}">${a}-${b}</button>`;
    }).join("");
    chunksEl.querySelectorAll(".ep-chunk-tab").forEach((b) => {
      b.addEventListener("click", () => {
        epSheetState.chunkIdx = Number(b.dataset.sc);
        renderEpisodeSheet();
      });
    });

    const start = epSheetState.chunkIdx * chunkSize;
    const end = Math.min(total, start + chunkSize);
    gridEl.innerHTML = eps.slice(start, end).map((ep, i) => {
      const realIdx = start + i;
      const label = ep.vidIndex || realIdx + 1;
      const isCur = realIdx === state.discover.currentEpIndex;
      const wave = isCur ? `<span class="ep-wave"><i></i><i></i><i></i></span>` : "";
      return `<button class="ep-sheet-btn ${isCur ? "active" : ""}" data-si="${realIdx}">${wave}${label}</button>`;
    }).join("");
    gridEl.querySelectorAll(".ep-sheet-btn").forEach((b) => {
      b.addEventListener("click", async () => {
        const targetIdx = Number(b.dataset.si);
        closeEpisodeSheet();
        if (!it || !detail || !eps[targetIdx]) return;
        state.discover.seriesLock = true;
        await playFeedEpisode(it, detail, targetIdx, eps[targetIdx]);
        prepareNeighborSlides();
      });
    });
  }

  async function openEpisodeSheet() {
    const it = state.discover.items[state.discover.currentIdx];
    if (!it) return;
    clearTimeout(epSheetState.closeTimer);
    epSheetState.open = true;
    epSheetState.expanded = false;
    epSheetState.tab = "episodes";
    epSheetState.chunkIdx = Math.floor((state.discover.currentEpIndex || 0) / 30);
    $("ep-sheet-tabs").querySelectorAll(".ep-tab-btn").forEach((b) => b.classList.toggle("active", b.dataset.eptab === "episodes"));
    $("ep-pane-episodes").hidden = false;
    $("ep-pane-intro").hidden = true;
    $("ep-pane-series").hidden = true;
    epSheetPanel.classList.remove("expanded", "dragging");
    epSheetPanel.style.height = "";
    epSheetPanel.style.transform = "";
    epSheetMask.hidden = false;
    renderEpisodeSheet();
    requestAnimationFrame(() => {
      epSheetMask.classList.add("open");
    });

    if (!state.discover.currentDetail || state.discover.currentDetail.meta?.seriesId !== it.seriesId) {
      try {
        const detail = await invoke("get_series_detail", { seriesId: it.seriesId });
        if (state.discover.items[state.discover.currentIdx]?.seriesId === it.seriesId && detail) {
          state.discover.currentDetail = detail;
          if (epSheetState.open) renderEpisodeSheet();
        }
      } catch {}
    }
  }

  async function playSeriesFullscreen(seriesId, title, cover, startEp = 1, returnTab = "") {
    const curIt = state.discover.items[state.discover.currentIdx];
    const curEpNum = (state.discover.currentDetail?.episodes?.[state.discover.currentEpIndex]?.vidIndex) || (state.discover.currentEpIndex + 1) || 1;

    // 情况 1：继续播放的就是当前推荐大屏里的同一部剧且同一集 -> 直接回去全屏续播，零中断！
    if (curIt && String(curIt.seriesId) === String(seriesId) && (!startEp || Number(startEp) === Number(curEpNum))) {
      if (state.tab !== "discover") switchTab("discover");
      state.discover.seriesLock = true;
      syncSeriesLockUI();
      if (feedVideo.src) {
        feedVideo.play().catch(() => {});
      }
      return;
    }

    // 情况 2：切换到新剧或指定集数 -> 直接进入全屏大屏单剧追剧模式
    const prevTab = returnTab || (state.tab !== "discover" ? state.tab : "");
    state.discover.returnTab = prevTab;
    if (state.tab !== "discover") {
      switchTab("discover");
    }

    const newItem = {
      seriesId: String(seriesId),
      title: title || "加载中...",
      cover: cover || "",
      episodeCnt: 0,
      tags: [],
      heatText: "",
      vid: "",
      contentType: 0,
    };

    if (!state.discover.items.length) {
      state.discover.items = [newItem];
      state.discover.currentIdx = 0;
    } else {
      const existIdx = state.discover.items.findIndex((x) => String(x.seriesId) === String(seriesId));
      if (existIdx >= 0) {
        state.discover.currentIdx = existIdx;
      } else {
        state.discover.items.splice(state.discover.currentIdx + 1, 0, newItem);
        state.discover.currentIdx = state.discover.currentIdx + 1;
      }
    }

    const it = state.discover.items[state.discover.currentIdx];
    state.discover.seriesLock = true;
    state.discover.currentDetail = null;
    state.discover.currentEpIndex = Math.max(0, (startEp || 1) - 1);
    syncSeriesLockUI();

    $("feed-title").textContent = it.title || title || "未命名短剧";
    $("feed-badge").hidden = true;
    $("feed-sub").textContent = "正在加载剧集...";
    $("feed-tags").textContent = "";
    feedStatus.textContent = "正在进入全屏播放...";
    feedStatus.hidden = false;

    if (it.cover || cover) {
      resolveCoverUrl(it.cover || cover).then((u) => {
        if (u && state.discover.items[state.discover.currentIdx]?.seriesId === it.seriesId) {
          feedBg.style.backgroundImage = `url("${u}")`;
          if (!feedVideo.src || feedVideo.readyState < 2) {
            feedPoster.src = u;
            feedPoster.hidden = false;
          }
        }
      });
    }

    try {
      const detail = await invoke("get_series_detail", { seriesId: it.seriesId });
      if (state.discover.items[state.discover.currentIdx]?.seriesId !== it.seriesId) return;
      state.discover.currentDetail = detail;
      const meta = (detail && detail.meta) || {};
      const eps = (detail && detail.episodes) || [];
      it.title = meta.title || it.title;
      it.cover = meta.cover || it.cover;
      it.episodeCnt = eps.length || it.episodeCnt;
      it.tags = meta.tags || it.tags || [];
      $("feed-title").textContent = it.title;
      $("feed-tags").textContent = (it.tags || []).slice(0, 4).map((t) => `#${t}`).join("  ");
      $("feed-btn-episodes").textContent = it.episodeCnt ? `选集 (${it.episodeCnt}) ›` : "选集 ›";

      if (!eps.length) {
        feedStatus.textContent = "暂无可播放剧集";
        return;
      }
      let epIdx = Math.max(0, (startEp || 1) - 1);
      if (epIdx >= eps.length) epIdx = 0;
      await playFeedEpisode(it, detail, epIdx, eps[epIdx]);
      prepareNeighborSlides();
    } catch (err) {
      const msg = String(err || "");
      if (msg.includes("分集列表为空")) {
        feedStatus.textContent = "该剧暂未上线（预约中），敬请期待";
        toast("该剧暂未上线（预约中），暂无法播放");
      } else {
        feedStatus.textContent = "加载剧集失败: " + err;
        toast("加载剧集失败: " + err);
      }
    }
  }

  $("dd-btn-play").addEventListener("click", () => {
    if (!ddState.seriesId) return;
    const { seriesId, title, cover, startEp } = ddState;
    closeDramaDetail(false);
    playSeriesFullscreen(seriesId, title, cover, startEp || 1, state.tab);
  });

  async function openDramaDetail(seriesId, title, cover, startEp = 1) {
    ddState.open = true;
    ddState.seriesId = seriesId;
    ddState.title = title || "";
    ddState.cover = cover || "";
    ddState.startEp = startEp || 1;
    ddState.totalEpisodes = 0;

    $("drama-detail-overlay").hidden = false;
    $("dd-scroll").scrollTop = 0;
    $("dd-sticky-title").textContent = title || "";
    $("dd-sticky-title").classList.remove("show");
    $("dd-title").textContent = title || "加载中...";
    $("dd-stats").textContent = "加载中...";
    $("dd-tags").innerHTML = "";
    $("dd-intro").textContent = "正在加载剧情简介...";
    $("dd-intro").classList.add("collapsed");
    $("dd-intro-toggle").hidden = true;
    $("dd-reviews-sec").hidden = true;
    $("dd-score-card").hidden = true;
    $("dd-reviews-rail").innerHTML = "";
    $("dd-related-sec").hidden = true;
    $("dd-related-rail").innerHTML = "";
    $("dd-guess-sec").hidden = true;
    $("dd-guess-grid").innerHTML = "";
    $("dd-cover").removeAttribute("src");

    const initFav = state.discover.favSet.has(seriesId);
    ddState.isFav = initFav;
    $("dd-btn-fav").classList.toggle("active", initFav);
    $("dd-btn-fav").textContent = initFav ? "★ 已收藏" : "☆ 收藏";

    if (cover) {
      resolveCoverUrl(cover).then((u) => {
        if (ddState.seriesId === seriesId && u) $("dd-cover").src = u;
      });
    }

    // 1. 拉剧集详情 + 收藏状态
    try {
      const [detail, favs] = await Promise.all([
        invoke("get_series_detail", { seriesId }),
        invoke("list_favorites").catch(() => []),
      ]);
      if (ddState.seriesId !== seriesId) return;
      const isFav = (favs || []).some((f) => f.seriesId === seriesId);
      ddState.isFav = isFav;
      $("dd-btn-fav").classList.toggle("active", isFav);
      $("dd-btn-fav").textContent = isFav ? "★ 已收藏" : "☆ 收藏";

      const meta = (detail && detail.meta) || {};
      const eps = (detail && detail.episodes) || [];
      ddState.title = meta.title || title || "";
      ddState.cover = meta.cover || cover || "";
      ddState.totalEpisodes = eps.length || 0;

      $("dd-title").textContent = ddState.title;
      $("dd-sticky-title").textContent = ddState.title;
      const statsParts = [];
      if (eps.length) statsParts.push(`全${eps.length}集`);
      if (meta.hotScore > 0) statsParts.push(`红果热度值${fmtCount(meta.hotScore, "")}`);
      else if (detail.followedCnt > 0) statsParts.push(`${fmtCount(detail.followedCnt, "")}人收藏`);
      $("dd-stats").textContent = statsParts.join(" · ");

      const tags = (meta.tags || []).slice(0, 6);
      $("dd-tags").innerHTML = tags.map((t) => `<button class="dd-tag-pill" data-tag="${esc(t)}">${esc(t)} ›</button>`).join("");
      $("dd-tags").querySelectorAll(".dd-tag-pill").forEach((btn) => {
        btn.addEventListener("click", () => {
          const kw = btn.dataset.tag;
          if (!kw) return;
          closeDramaDetail(false);
          switchTab("search");
          $("search-input").value = kw;
          doSearch(true);
        });
      });

      const introText = (meta.intro || "暂无剧情简介").trim();
      $("dd-intro").textContent = introText;
      if (introText.length > 52) {
        $("dd-intro-toggle").hidden = false;
        $("dd-intro-toggle").textContent = "展开";
      }

      if (ddState.cover) {
        resolveCoverUrl(ddState.cover).then((u) => {
          if (ddState.seriesId === seriesId && u) $("dd-cover").src = u;
        });
      }
    } catch (err) {
      if (ddState.seriesId === seriesId) {
        const msg = String(err || "");
        if (msg.includes("分集列表为空")) {
          $("dd-stats").textContent = "预约中 · 暂未上线";
          $("dd-intro").textContent = "该剧当前处于预约/筹备阶段，暂未发布正片剧集，敬请期待。";
        } else {
          $("dd-intro").textContent = "加载剧集信息失败: " + err;
        }
      }
    }

    // 2. 并行拉红果评分 + 横向热评卡片
    invoke("get_series_reviews", { seriesId, cursor: "" })
      .then((rev) => {
        if (ddState.seriesId !== seriesId || !rev) return;
        const list = (rev.items || []).slice(0, 12);
        const total = rev.total || list.length;
        if (!rev.score && !list.length) return;
        $("dd-reviews-title").textContent = total ? `剧评 · ${total}` : "剧评";
        if (rev.score) {
          $("dd-score-num").textContent = String(rev.score);
          $("dd-score-cnt").textContent = `${fmtCount(rev.scoreCnt, "0")}人评分`;
          const starN = Math.max(1, Math.min(5, Math.round(Number(rev.score) / 2)));
          $("dd-score-stars").textContent = "★".repeat(starN) + "☆".repeat(5 - starN);
          $("dd-score-card").hidden = false;
        }
        const rail = $("dd-reviews-rail");
        rail.innerHTML = list.map((c) => {
          const starN = c.score ? Math.max(1, Math.min(5, Math.round(Number(c.score) / 2))) : 5;
          return `
            <article class="dd-review-card">
              <div class="dd-review-head">
                <div class="dd-review-user">
                  <img class="dd-review-avatar" data-cover="${esc(c.avatar || "")}" alt="" />
                  <span class="dd-review-name">${esc(c.userName || "观众")}</span>
                  <span class="dd-review-stars">${"★".repeat(starN)}</span>
                </div>
                <span class="dd-review-like">♡ ${fmtCount(c.diggCount, "0")}</span>
              </div>
              <div class="dd-review-text">${esc(c.text)}</div>
            </article>`;
        }).join("");
        hydrateCovers(rail);
        $("dd-reviews-sec").hidden = false;
      })
      .catch(() => {});

    // 3. 并行拉相关作品（横向排） + 猜你喜欢（2列大海报）
    (async () => {
      try {
        const baseTitle = extractBaseSeriesTitle(ddState.title || title);
        const rel = await invoke("get_related_series", { seriesId }).catch(() => null);
        if (ddState.seriesId !== seriesId) return;

        const worksMap = new Map();
        const putWork = (w) => {
          if (!w || !w.seriesId) return;
          const sid = String(w.seriesId);
          if (!worksMap.has(sid)) {
            worksMap.set(sid, {
              seriesId: sid,
              title: w.title || "",
              cover: w.cover || "",
              tag: w.tag || w.season || "",
            });
          }
        };
        ((rel && rel.works) || []).forEach(putWork);

        if (baseTitle.length >= 2 && (extractSeasonNum(ddState.title) > 0 || worksMap.size > 0)) {
          const sr = await invoke("search_series", { query: baseTitle, offset: 0, searchId: "" }).catch(() => null);
          if (ddState.seriesId !== seriesId) return;
          for (const it of (sr && sr.items) || []) {
            if (it.seriesId && it.title && it.title.includes(baseTitle)) {
              putWork({ seriesId: it.seriesId, title: it.title, cover: it.cover, tag: "" });
            }
          }
        }

        const works = Array.from(worksMap.values());
        works.sort((a, b) => {
          const na = extractSeasonNum(a.tag || a.title);
          const nb = extractSeasonNum(b.tag || b.title);
          if (na > 0 && nb > 0 && na !== nb) return na - nb;
          return 0;
        });

        if (works.length > 0) {
          const relRail = $("dd-related-rail");
          relRail.innerHTML = works.slice(0, 14).map((w, i) => {
            const isCur = w.seriesId === seriesId;
            const badge = isCur ? "当前" : (w.tag || (extractSeasonNum(w.title) > 0 ? seasonShortLabel(w, baseTitle) : "同IP"));
            return `
              <article class="dd-rel-card" data-widx="${i}">
                <div class="dd-rel-cover-wrap">
                  <img data-cover="${esc(w.cover)}" alt="" />
                  ${badge ? `<span class="dd-rel-badge">${esc(badge)}</span>` : ""}
                </div>
                <div class="dd-rel-title">${esc(w.title)}</div>
              </article>`;
          }).join("");
          relRail.querySelectorAll(".dd-rel-card").forEach((el) => {
            el.addEventListener("click", () => {
              const target = works[Number(el.dataset.widx)];
              if (!target || target.seriesId === ddState.seriesId) return;
              closeDramaDetail(false);
              openSeries(target.seriesId, target.title, target.cover, 1);
            });
          });
          hydrateCovers(relRail);
          $("dd-related-sec").hidden = false;
        }

        const guess = ((rel && rel.guess) || []).filter((g) => g && g.seriesId && String(g.seriesId) !== seriesId);
        if (guess.length > 0) {
          const guessGrid = $("dd-guess-grid");
          guessGrid.innerHTML = guess.slice(0, 12).map((g, i) => `
            <article class="dd-guess-card" data-gidx="${i}">
              <img data-cover="${esc(g.cover)}" alt="" />
              <div class="dd-guess-mask">
                <div class="dd-guess-title">${esc(g.title)}</div>
                ${g.tag ? `<div class="dd-guess-sub">${esc(g.tag)}</div>` : ""}
              </div>
            </article>`).join("");
          guessGrid.querySelectorAll(".dd-guess-card").forEach((el) => {
            el.addEventListener("click", () => {
              const target = guess[Number(el.dataset.gidx)];
              if (!target) return;
              closeDramaDetail(false);
              openSeries(target.seriesId, target.title, target.cover, 1);
            });
          });
          hydrateCovers(guessGrid);
          $("dd-guess-sec").hidden = false;
        }
      } catch {}
    })();
  }

  async function openSeries(seriesId, title, cover, startEp) {
    // 手机端统一走原版红果全屏大屏播放 + 底部弹出选集抽屉，不再打开上下分栏播放页
    if (window.innerWidth < 768) {
      playSeriesFullscreen(seriesId, title, cover, startEp || 1, state.tab);
      return;
    }
    state.player.open = true;
    state.player.seriesId = seriesId;
    state.player.title = title || "";
    state.player.cover = cover || "";
    state.player.episodes = [];
    $("player-overlay").hidden = false;
    $("player-scroll").scrollTop = 0;
    $("player-title").textContent = title || "加载中...";
    $("player-sub").textContent = "正在加载选集...";
    $("detail-hero-title").textContent = title || "加载中...";
    $("detail-hero-stats").textContent = "";
    $("detail-hero-badges").innerHTML = "";
    $("series-intro").textContent = "";
    $("player-reviews-section").hidden = true;
    $("player-related-section").hidden = true;
    $("episode-grid").innerHTML = "";
    playerProgressFill.style.width = "0%";
    playerTime.textContent = "00:00 / 00:00";
    playerPlayIndicator.hidden = true;
    statusEl.textContent = "正在获取剧集信息...";
    statusEl.hidden = false;

    if (cover) {
      resolveCoverUrl(cover).then((u) => {
        if (state.player.seriesId === seriesId && u) {
          playerBg.style.backgroundImage = `url("${u}")`;
          $("detail-hero-cover").src = u;
        }
      });
    }

    try {
      const [detail, favs] = await Promise.all([
        invoke("get_series_detail", { seriesId }),
        invoke("list_favorites").catch(() => []),
      ]);
      if (state.player.seriesId !== seriesId) return;
      const isFav = (favs || []).some((f) => f.seriesId === seriesId);
      $("btn-fav").textContent = isFav ? "★ 已收藏" : "☆ 收藏";
      const meta = detail.meta || {};
      state.player.title = meta.title || title;
      state.player.cover = meta.cover || cover;
      state.player.episodes = detail.episodes || [];

      $("player-title").textContent = state.player.title;
      $("detail-hero-title").textContent = state.player.title;
      const epTotal = state.player.episodes.length;
      const statsParts = [];
      if (epTotal) statsParts.push(`共${epTotal}集`);
      if (meta.hotScore > 0) statsParts.push(`${fmtCount(meta.hotScore, "")}热度`);
      $("detail-hero-stats").textContent = statsParts.join(" · ");

      const badgeHtml = [];
      const followCnt = detail.followedCnt || meta.followedCnt || 0;
      if (followCnt > 0) badgeHtml.push(`<span class="rank-pill">${fmtCount(followCnt, "")}收藏</span>`);
      if (meta.playCnt > 0) badgeHtml.push(`<span class="rank-pill">${fmtCount(meta.playCnt, "")}次播放</span>`);
      if (meta.season) badgeHtml.push(`<span class="rank-pill tag-new">${esc(meta.season)}</span>`);
      (meta.tags || []).slice(0, 5).forEach((t) => badgeHtml.push(`<span class="rank-pill">${esc(t)}</span>`));
      $("detail-hero-badges").innerHTML = badgeHtml.join("");

      $("series-intro").textContent = meta.intro || "暂无简介";
      $("ep-count-label").textContent = `选集（共 ${epTotal} 集）`;

      if (state.player.cover) {
        resolveCoverUrl(state.player.cover).then((u) => {
          if (state.player.seriesId === seriesId && u) {
            playerBg.style.backgroundImage = `url("${u}")`;
            $("detail-hero-cover").src = u;
          }
        });
      }

      // 异步加载热评卡片与相关作品海报墙（不阻塞首集起播）
      loadPlayerReviews(seriesId);
      loadSeriesRelated(seriesId, state.player.title, state.player.cover, meta.season);

      let idx = Math.max(0, (startEp || 1) - 1);
      if (idx >= state.player.episodes.length) idx = 0;
      state.player.chunkIdx = Math.floor(idx / 50);
      renderEpisodes();
      if (state.player.episodes.length > 0) {
        playEpisodeAt(idx);
      } else {
        statusEl.textContent = "暂无可播放剧集";
      }
    } catch (err) {
      const msg = String(err || "");
      if (msg.includes("分集列表为空")) {
        statusEl.textContent = "该剧暂未上线（预约中），暂无法播放";
        toast("该剧暂未上线（预约中），敬请期待");
      } else {
        statusEl.textContent = "加载失败: " + err;
        toast("加载剧集详情失败: " + err);
      }
    }
  }

  function renderEpisodes() {
    const total = state.player.episodes.length;
    const chunks = Math.ceil(total / 50);
    const chunkEl = $("ep-chunks");
    chunkEl.innerHTML = Array.from({ length: chunks }, (_, i) => {
      const a = i * 50 + 1;
      const b = Math.min(total, (i + 1) * 50);
      return `<button class="chip ${i === state.player.chunkIdx ? "active" : ""}" data-c="${i}">${a}-${b}</button>`;
    }).join("");
    chunkEl.querySelectorAll(".chip").forEach((b) => {
      b.addEventListener("click", () => {
        state.player.chunkIdx = Number(b.dataset.c);
        renderEpisodes();
      });
    });

    const start = state.player.chunkIdx * 50;
    const end = Math.min(total, start + 50);
    const grid = $("episode-grid");
    grid.innerHTML = state.player.episodes.slice(start, end).map((ep, i) => {
      const realIdx = start + i;
      const label = ep.vidIndex || realIdx + 1;
      return `<button class="ep-btn ${realIdx === state.player.epIndex ? "active" : ""}" data-i="${realIdx}">${label}</button>`;
    }).join("");
    grid.querySelectorAll(".ep-btn").forEach((b) => {
      b.addEventListener("click", () => playEpisodeAt(Number(b.dataset.i)));
    });
  }

  async function playEpisodeAt(idx, seekTo = 0) {
    if (idx < 0 || idx >= state.player.episodes.length) return;
    state.player.epIndex = idx;
    state.player.chunkIdx = Math.floor(idx / 50);
    renderEpisodes();

    const ep = state.player.episodes[idx];
    const token = ++state.player.playToken;
    const epNum = ep.vidIndex || idx + 1;
    $("player-sub").textContent = `第 ${epNum} 集 · 准备中...`;
    statusEl.textContent = `正在解密第 ${epNum} 集...`;
    statusEl.hidden = false;

    const def = state.player.quality ? Number(state.player.quality) : null;
    try {
      const res = await invoke("prepare_stream", { vid: ep.vid, definition: def });
      if (token !== state.player.playToken) return;
      syncPlayerLabels(res.definition);
      $("player-sub").textContent = `第 ${epNum} 集 · ${res.definition}P`;
      videoEl.src = res.url;
      videoEl.playbackRate = state.player.rate;
      if (seekTo > 0) {
        videoEl.addEventListener("loadedmetadata", () => {
          videoEl.currentTime = seekTo;
        }, { once: true });
      }
      await videoEl.play().catch(() => {});
      statusEl.hidden = true;

      // 后台 Lazy-Drain 预热下一集（仅 128KB 头包，不抢当前播放带宽）
      const nextEp = state.player.episodes[idx + 1];
      if (nextEp && nextEp.vid) {
        invoke("prepare_stream", { vid: nextEp.vid, definition: def, lazy: true }).catch(() => {});
      }
    } catch (err) {
      if (token !== state.player.playToken) return;
      statusEl.textContent = "播放失败: " + err;
      toast("播放失败: " + err);
    }
  }

  function closePlayer() {
    state.player.open = false;
    state.player.playToken++;
    videoEl.pause();
    videoEl.removeAttribute("src");
    videoEl.load();
    $("player-overlay").hidden = true;
  }

  // ---- 桌面端键盘快捷键 ----
  window.addEventListener("keydown", (e) => {
    if (e.target && (e.target.tagName === "INPUT" || e.target.tagName === "SELECT")) return;
    if (dlOpen) {
      if (e.key === "Escape") closeDislikeSheet();
      return;
    }
    if (lpOpen) {
      if (e.key === "Escape") closeLongPressSheet();
      return;
    }
    if (epSheetState.open) {
      if (e.key === "Escape") closeEpisodeSheet();
      return;
    }
    if (ddState.open) {
      if (e.key === "Escape") closeDramaDetail(true);
      return;
    }
    if (state.player.open) {
      if (e.code === "Space" || e.key === "k" || e.key === "K") {
        e.preventDefault();
        if (videoEl.paused) videoEl.play().catch(() => {}); else videoEl.pause();
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        videoEl.currentTime = Math.min(videoEl.duration || 0, videoEl.currentTime + 5);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        videoEl.currentTime = Math.max(0, videoEl.currentTime - 5);
      } else if (e.key === "n" || e.key === "N") {
        playEpisodeAt(state.player.epIndex + 1);
      } else if (e.key === "Escape") {
        closePlayer();
      }
      return;
    }
    if (state.tab === "discover") {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        commitSlideStep(1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        commitSlideStep(-1);
      } else if (e.code === "Space" || e.key === "k" || e.key === "K") {
        e.preventDefault();
        toggleFeedPlay();
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        feedVideo.currentTime = Math.min(feedVideo.duration || 0, feedVideo.currentTime + 5);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        feedVideo.currentTime = Math.max(0, feedVideo.currentTime - 5);
      } else if (e.key === "Escape" && state.discover.seriesLock) {
        state.discover.seriesLock = false;
        syncSeriesLockUI();
        toast("已退出单剧追剧");
      }
    }
  });

  // ---- 滚动到底部自动加载（片库 / 榜单 / 搜索 / 评论） ----
  const mainViewEl = document.querySelector(".main-view");
  if (mainViewEl) {
    mainViewEl.addEventListener("scroll", () => {
      const remain = mainViewEl.scrollHeight - mainViewEl.scrollTop - mainViewEl.clientHeight;
      if (remain > 360) return;
      if (state.tab === "browse" && state.browse.hasMore && !state.browse.loading) {
        loadBrowse(false);
      } else if (state.tab === "rank" && state.rank.hasMore && !state.rank.loading) {
        loadRank(false);
      } else if (state.tab === "search" && state.search.hasMore && !state.search.loading) {
        loadSearch(false);
      }
    }, { passive: true });
  }

  const commentListEl = $("comment-list");
  if (commentListEl) {
    commentListEl.addEventListener("scroll", () => {
      const remain = commentListEl.scrollHeight - commentListEl.scrollTop - commentListEl.clientHeight;
      if (remain <= 220 && state.comments.hasMore && !state.comments.loading) {
        loadComments(false);
      }
    }, { passive: true });
  }

  // iOS WKWebView 防黑条兜底：键盘收起 / 旋转 / 切回前台时立即归零顶层滚动偏移
  const resetIosViewportScroll = () => {
    if (window.scrollY !== 0 || window.scrollX !== 0) {
      window.scrollTo(0, 0);
    }
  };
  window.addEventListener("focusout", () => setTimeout(resetIosViewportScroll, 60));
  window.addEventListener("orientationchange", () => setTimeout(resetIosViewportScroll, 120));
  window.addEventListener("pageshow", resetIosViewportScroll);
  if (window.visualViewport) {
    window.visualViewport.addEventListener("resize", resetIosViewportScroll);
  }

  // 加载账号状态 + 收藏集合 + 首屏启动 + 后台静默预热片库与榜单
  refreshAccountStatus();
  invoke("list_favorites").then((favs) => {
    state.discover.favSet = new Set((favs || []).map((f) => f.seriesId));
    refreshFeedFavBtn();
  }).catch(() => {});
  loadDiscover(true).then(() => {
    setTimeout(() => {
      // 后台静默预热另外两个频道（漫剧 36 / 真人剧 39）首页数据，保证左右横滑 0ms 秒切不卡顿
      ["36", "39"].forEach((ch) => {
        if (ch !== state.discover.channel && !pageCache.discover.has(ch)) {
          invoke("get_recommend", { tab: ch, sessionId: "", offset: 0, refresh: false, filterIds: recentFilterIds() })
            .then((page) => {
              const items = (page && page.items) || [];
              if (items.length > 0 && !pageCache.discover.has(ch)) {
                pageCache.discover.set(ch, {
                  items,
                  nextOffset: page.nextOffset || 0,
                  sessionId: page.sessionId || "",
                  hasMore: true,
                });
                saveFeedSnapshot(ch, items);
              }
            })
            .catch(() => {});
        }
      });
      if (state.browse.items.length === 0) {
        invoke("get_browse", { needPanel: true, filters: {}, offset: 0, sessionId: "" })
          .then((dto) => {
            if (dto.panel && state.browse.panel.length === 0) {
              state.browse.panel = dto.panel;
              renderBrowsePanel();
            }
            const page = dto.page || {};
            pageCache.browse.set("{}", {
              items: page.items || [],
              nextOffset: page.nextOffset || 0,
              sessionId: page.sessionId || "",
              hasMore: Boolean(page.hasMore),
            });
            (page.items || []).slice(0, 8).forEach((it) => resolveCoverUrl(it.cover));
          }).catch(() => {});
      }
      if (state.rank.items.length === 0) {
        invoke("get_rank", { selected: "", sub: "", offset: 0, sessionId: "", rankVersion: "" })
          .then(async (page) => {
            if (page.tabs && page.tabs.length && state.rank.tabs.length === 0) {
              state.rank.tabs = page.tabs;
              state.rank.tabIdx = pickDefaultRankTabIdx(page.tabs);
              state.rank.subIdx = 0;
              renderRankTabs();
              const defTab = state.rank.tabs[state.rank.tabIdx];
              const defSub = (defTab && (defTab.subs || []))[0];
              if (defTab && defSub) {
                const hot = await invoke("get_rank", {
                  selected: defTab.id,
                  sub: defSub.id,
                  offset: 0,
                  sessionId: "",
                  rankVersion: page.rankVersion || "",
                });
                const savedKey = `${defTab.id}|${defSub.id}`;
                pageCache.rank.set(savedKey, {
                  items: hot.items || [],
                  nextOffset: hot.nextOffset || 0,
                  sessionId: hot.sessionId || "",
                  rankVersion: hot.rankVersion || "",
                  hasMore: Boolean(hot.hasMore),
                });
                (hot.items || []).slice(0, 6).forEach((it) => resolveCoverUrl(it.cover));
              }
            }
          }).catch(() => {});
      }
    }, 1800);
  });
})();
