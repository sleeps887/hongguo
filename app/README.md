# 红果短剧 · 纯 Rust 跨平台客户端（Windows / Android / iOS）

本工程直接复用仓库内 [macos/crates/](../macos/crates) 的纯 Rust 字节系签名引擎（`hongguo-signer`）、官方接口库（`hongguo-api`）和纯 Rust 离线解密流式代理（`decrypt.rs` + `stream_proxy.rs`），**零 Python、零 JVM、零 FFmpeg**，一套代码同时编译为：

- **Windows**：`hongguo-cross.exe` / `hongguo-cross_1.2.0_x64-setup.exe`
- **Android**：`app-universal-release.apk`（ARM64）
- **iOS**：`Hongguo-1.2.0-iOS-unsigned.ipa`（ARM64）

---

## 一、最省事方式：GitHub Actions 自动同时打出三端安装包

不需要在本机装 Android SDK/NDK，也不需要买 Mac：

1. 将当前仓库推送到你的 GitHub 仓库（公开或私有均可）。
2. 打开 GitHub 仓库 -> **Actions** -> 选择 **Build Cross-Platform (Windows EXE / Android APK / iOS IPA)** -> 点击 **Run workflow**。
3. 等待约 8–12 分钟，在页面底部 **Artifacts** 直接下载三个安装包：
   - `windows-exe-installer`：Windows `.exe` 与安装程序
   - `android-arm64-apk`：安卓 `.apk`，传到手机直接安装
   - `ios-arm64-ipa`：苹果无签名 `.ipa`
     - **TrollStore（巨魔）设备**：直接导入永久免签安装
     - **普通未越狱 iPhone**：用 **Sideloadly / AltStore / SideStore** 签名安装，或使用个人开发者证书重签

---

## 二、Windows 本机直接编译 `.exe`

### 1. 安装依赖（仅需一次）

```powershell
# 安装 Rust 工具链（如未安装 Visual Studio C++ Build Tools，安装程序会提示一并勾选）
winget install Rustlang.Rustup
# 重开终端后确认版本 >= 1.88
rustc --version
```

### 2. 编译运行与打包

```powershell
cd d:\keyan\hongguo-desktop\app
npm install
npm run build:win
```

构建产物位置：
- 绿色单文件主程序：`app\src-tauri\target\release\hongguo-cross.exe`
- NSIS 安装程序：`app\src-tauri\target\release\bundle\nsis\*.exe`

---

## 三、Windows 本机直接编译 Android `.apk`

```powershell
# 1. 添加 Rust Android 编译目标
rustup target add aarch64-linux-android

# 2. 确保已安装 JDK 17 与 Android SDK/NDK，并设置环境变量：
#    JAVA_HOME / ANDROID_HOME / NDK_HOME

# 3. 初始化并打 APK
cd d:\keyan\hongguo-desktop\app
npx tauri android init
# 注意：检查 src-tauri/gen/android/app/src/main/AndroidManifest.xml，
# 确保 <application> 标签带有 android:usesCleartextTraffic="true"（用于连接本机 127.0.0.1 解密流代理）
npx tauri android build --apk --target aarch64
```

APK 产物位置：`app\src-tauri\gen\android\app\build\outputs\apk\`。
