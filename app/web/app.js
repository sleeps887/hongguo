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
    discover: { channel: "16", items: [], nextOffset: 0, sessionId: "", hasMore: false, loading: false },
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

  // ---- 跨平台封面加载与 HEIC 自动解码（支持 Windows/Android/iOS） ----
  const coverCache = new Map();
  const coverInflight = new Map();
  let heifDecoderInstance = null;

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
          if (coverCache.size > 200) {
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
      resolveCoverUrl(raw).then((url) => {
        if (url) img.src = url;
      });
    });
  }

  // ---- 导航切换 ----
  document.querySelectorAll(".nav-btn").forEach((btn) => {
    btn.addEventListener("click", () => switchTab(btn.dataset.tab));
  });

  function switchTab(tab) {
    state.tab = tab;
    document.querySelectorAll(".nav-btn").forEach((b) => b.classList.toggle("active", b.dataset.tab === tab));
    document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + tab));
    if (tab === "discover" && state.discover.items.length === 0) loadDiscover(true);
    if (tab === "browse" && state.browse.items.length === 0) loadBrowse(true);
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

  // ---- 推荐流 ----
  $("discover-channels").addEventListener("click", (e) => {
    const btn = e.target.closest(".chip");
    if (!btn) return;
    state.discover.channel = btn.dataset.channel;
    $("discover-channels").querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c === btn));
    loadDiscover(true);
  });
  $("btn-refresh-discover").addEventListener("click", () => loadDiscover(true));
  $("btn-more-discover").addEventListener("click", () => loadDiscover(false));

  async function loadDiscover(reset) {
    if (state.discover.loading) return;
    state.discover.loading = true;
    const grid = $("discover-grid");
    if (reset) {
      state.discover.items = [];
      state.discover.nextOffset = 0;
      state.discover.sessionId = "";
      grid.innerHTML = `<div class="empty-tip">正在加载推荐...</div>`;
    }
    try {
      const targetCount = reset ? 12 : state.discover.items.length + 12;
      for (let round = 0; round < 4; round++) {
        const page = await invoke("get_recommend", {
          tab: state.discover.channel,
          sessionId: state.discover.sessionId,
          offset: state.discover.nextOffset,
        });
        const incoming = page.items || [];
        const seen = new Set(state.discover.items.map((x) => x.seriesId));
        for (const it of incoming) {
          if (it.seriesId && !seen.has(it.seriesId)) {
            seen.add(it.seriesId);
            state.discover.items.push(it);
          }
        }
        state.discover.nextOffset = page.nextOffset || 0;
        state.discover.sessionId = page.sessionId || state.discover.sessionId;
        state.discover.hasMore = Boolean(page.hasMore);
        if (!state.discover.hasMore || state.discover.items.length >= targetCount || incoming.length === 0) break;
      }
      renderCardGrid(grid, state.discover.items, (it) => openSeries(it.seriesId, it.title, it.cover, 1));
      $("btn-more-discover").hidden = !state.discover.hasMore;
    } catch (err) {
      toast("加载推荐失败: " + err);
      if (reset) grid.innerHTML = `<div class="empty-tip">加载失败：${esc(err)}</div>`;
    } finally {
      state.discover.loading = false;
    }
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
    state.browse.loading = true;
    const grid = $("browse-grid");
    if (reset) {
      state.browse.items = [];
      state.browse.nextOffset = 0;
      state.browse.sessionId = "";
      grid.innerHTML = `<div class="empty-tip">正在加载片库...</div>`;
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
      renderCardGrid(grid, state.browse.items, (it) => openSeries(it.seriesId, it.title, it.cover, 1));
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
      `<button class="chip ${i === state.rank.tabIdx ? "active" : ""}" data-i="${i}">${esc(t.name)}</button>`
    ).join("");
    const curTab = state.rank.tabs[state.rank.tabIdx];
    const subs = (curTab && curTab.subLists) || [];
    subsEl.innerHTML = subs.map((s, i) =>
      `<button class="chip ${i === state.rank.subIdx ? "active" : ""}" data-i="${i}">${esc(s.name)}</button>`
    ).join("");

    tabsEl.querySelectorAll(".chip").forEach((b) => {
      b.addEventListener("click", () => {
        state.rank.tabIdx = Number(b.dataset.i);
        state.rank.subIdx = 0;
        renderRankTabs();
        loadRank(true);
      });
    });
    subsEl.querySelectorAll(".chip").forEach((b) => {
      b.addEventListener("click", () => {
        state.rank.subIdx = Number(b.dataset.i);
        renderRankTabs();
        loadRank(true);
      });
    });
  }

  async function loadRank(reset) {
    if (state.rank.loading) return;
    state.rank.loading = true;
    const listEl = $("rank-list");
    if (reset) {
      state.rank.items = [];
      state.rank.nextOffset = 0;
      state.rank.sessionId = "";
      listEl.innerHTML = `<div class="empty-tip">正在加载榜单...</div>`;
    }
    const curTab = state.rank.tabs[state.rank.tabIdx];
    const curSub = curTab && curTab.subLists && curTab.subLists[state.rank.subIdx];
    try {
      const page = await invoke("get_rank", {
        selected: curTab ? curTab.id : "",
        sub: curSub ? curSub.id : "",
        offset: state.rank.nextOffset,
        sessionId: state.rank.sessionId,
        rankVersion: state.rank.rankVersion,
      });
      if (page.tabs && page.tabs.length && state.rank.tabs.length === 0) {
        state.rank.tabs = page.tabs;
        renderRankTabs();
      }
      state.rank.items = reset ? (page.items || []) : state.rank.items.concat(page.items || []);
      state.rank.nextOffset = page.nextOffset || 0;
      state.rank.sessionId = page.sessionId || state.rank.sessionId;
      state.rank.rankVersion = page.rankVersion || state.rank.rankVersion;
      state.rank.hasMore = Boolean(page.hasMore);

      listEl.innerHTML = state.rank.items.map((it, idx) => `
        <article class="rank-item" data-idx="${idx}">
          <div class="rank-num ${idx < 3 ? "top" : ""}">${idx + 1}</div>
          <img class="rank-cover" data-cover="${esc(it.cover)}" alt="" />
          <div class="rank-info">
            <div class="rank-title">${esc(it.title)}</div>
            <div class="rank-desc">${esc(it.subTitle || it.description || "")}</div>
            <div class="rank-heat">${esc(it.recText || (it.secondaryInfos || []).join(" · "))}</div>
          </div>
        </article>`).join("");
      listEl.querySelectorAll(".rank-item").forEach((el) => {
        el.addEventListener("click", () => {
          const it = state.rank.items[Number(el.dataset.idx)];
          openSeries(it.seriesId, it.title, it.cover, 1);
        });
      });
      hydrateCovers(listEl);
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
      $("btn-more-search").hidden = !state.search.hasMore;
    } catch (err) {
      toast("搜索失败: " + err);
    } finally {
      state.search.loading = false;
    }
  }

  // ---- 我的（历史 / 收藏） ----
  $("library-tabs").addEventListener("click", (e) => {
    const btn = e.target.closest(".chip");
    if (!btn) return;
    state.library.mode = btn.dataset.lib;
    $("library-tabs").querySelectorAll(".chip").forEach((c) => c.classList.toggle("active", c === btn));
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
      renderCardGrid(grid, state.library.history, (it) => openSeries(it.seriesId, it.title, it.cover, it.episode || 1));
    } else {
      renderCardGrid(grid, state.library.favorites, (it) => openSeries(it.seriesId, it.title, it.cover, 1));
    }
  }

  // ---- 播放与选集 ----
  const videoEl = $("video-el");
  const statusEl = $("video-status");
  $("sel-rate").value = String(state.player.rate);
  $("sel-quality").value = state.player.quality;

  $("btn-close-player").addEventListener("click", closePlayer);
  $("btn-prev-ep").addEventListener("click", () => playEpisodeAt(state.player.epIndex - 1));
  $("btn-next-ep").addEventListener("click", () => playEpisodeAt(state.player.epIndex + 1));

  $("sel-rate").addEventListener("change", (e) => {
    state.player.rate = Number(e.target.value) || 1;
    localStorage.setItem("hg:rate", String(state.player.rate));
    videoEl.playbackRate = state.player.rate;
  });

  $("sel-quality").addEventListener("change", (e) => {
    state.player.quality = e.target.value;
    localStorage.setItem("hg:quality", state.player.quality);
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
      $("btn-fav").textContent = added ? "已收藏" : "收藏";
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
        positionSec: videoEl.currentTime || 0,
        durationSec: videoEl.duration || 0,
        updatedAt: now,
      },
    }).catch(() => {});
  });

  async function openSeries(seriesId, title, cover, startEp) {
    state.player.open = true;
    state.player.seriesId = seriesId;
    state.player.title = title || "";
    state.player.cover = cover || "";
    state.player.episodes = [];
    $("player-overlay").hidden = false;
    $("player-title").textContent = title || "加载中...";
    $("player-sub").textContent = "正在加载选集...";
    $("series-intro").textContent = "";
    $("episode-grid").innerHTML = "";
    statusEl.textContent = "正在获取剧集信息...";
    statusEl.hidden = false;

    try {
      const [detail, favs] = await Promise.all([
        invoke("get_series_detail", { seriesId }),
        invoke("list_favorites").catch(() => []),
      ]);
      const isFav = (favs || []).some((f) => f.seriesId === seriesId);
      $("btn-fav").textContent = isFav ? "已收藏" : "收藏";
      state.player.title = (detail.meta && detail.meta.title) || title;
      state.player.cover = (detail.meta && detail.meta.cover) || cover;
      state.player.episodes = detail.episodes || [];
      $("player-title").textContent = state.player.title;
      $("series-intro").textContent = (detail.meta && detail.meta.intro) || "";
      $("ep-count-label").textContent = `选集（共 ${state.player.episodes.length} 集）`;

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
      statusEl.textContent = "加载失败: " + err;
      toast("加载剧集详情失败: " + err);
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
      $("player-sub").textContent = `第 ${epNum} 集 · ${res.definition}p · ${res.codec || "MP4"}`;
      videoEl.src = res.url;
      videoEl.playbackRate = state.player.rate;
      if (seekTo > 0) {
        videoEl.addEventListener("loadedmetadata", () => {
          videoEl.currentTime = seekTo;
        }, { once: true });
      }
      await videoEl.play().catch(() => {});
      statusEl.hidden = true;

      // 后台预热下一集
      const nextEp = state.player.episodes[idx + 1];
      if (nextEp && nextEp.vid) {
        invoke("prepare_stream", { vid: nextEp.vid, definition: def }).catch(() => {});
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
    if (!state.player.open) return;
    if (e.target && (e.target.tagName === "INPUT" || e.target.tagName === "SELECT")) return;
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
  });

  // 首屏启动
  loadDiscover(true);
})();
