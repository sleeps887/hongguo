# 红果 · macOS 纯 Rust 原生客户端

独立纯 Rust 工程（零 JVM、零 Python、零 WebView、零 FFmpeg）。

- **签名与官方协议**：内置纯 Rust 字节系签名（`crates/hongguo-signer`：X-Gorgon / X-Argus / X-Ladon / X-Helios / X-Medusa / MetaSec v5 + TT-Encrypt V5 自动设备注册）与官方 App 接口层（`crates/hongguo-api`）。
- **完整官方片库**：实时多维筛选（`landpage/v1/`）、官方全榜单与子榜（`bookmall/cell/change/v`）、全站分页搜索（`search/tab/v`）、剧集详情与完整选集列表（`multi_video_detail/v1/`）。
- **纯 Rust 离线解密 + 原生硬解**：`src/decrypt.rs` 离线解包 `spade_a` 并执行 AES-128-CTR 解密 + 原地去除 `encv`/`enca`/`sinf`/`senc` 加密盒，直接交给 macOS `AVFoundation` / `AVPlayer` 硬解播放 HEVC/H.264（支持清晰度切换、0.75x–3x 倍速、自动清理最近 8 个流缓存）。
- **原生界面**：GPUI + AppKit + SQLite 本地片库管理。数据目录：`~/Library/Application Support/HongguoNative/`。

## 构建与运行

目标 macOS 13+（Apple Silicon 验证，Rust 1.94+）。在 `macos/` 下执行：

```sh
./start.command                   # 构建、临时签名并打开红果.app
./start.command --build-only      # 只构建
./start.command --release --build-only
```

开发与验证：

```sh
export PATH="$HOME/.cargo/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo test -p hongguo
cargo test -p hongguo live_official_api_end_to_end -- --ignored --nocapture
cargo clippy -p hongguo --no-deps --all-targets -- -D warnings
```
