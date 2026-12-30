<p align="center">
  <a href="https://github.com/libcyz/ossup/releases">
    <img src="./docs/banner.png" alt="OSSUP" width="100%">
  </a>
</p>

<p align="center">
  <a href="#下载安装">下载安装</a> ·
  <a href="#本地构建">本地构建</a> ·
  <a href="#参考">参考</a> ·
  <a href="https://github.com/libcyz/ossup/releases">Releases</a>
</p>
OSSUP 是一个原生跨平台阿里云 OSS 桌面客户端，由纯 C11 核心库 libossup 与 GPUI 原生 GPU 渲染界面驱动，支持 Windows、macOS 与 Linux。

- **原生轻量**：零 Electron、零 WebView，支持网格 / 详情 / 紧凑列表 / 平铺四种虚拟化视图与按需缩略图加载。
- **TUN 绕行直连**：自动探测物理网卡出口路由，绕过系统代理/虚拟网卡直连 OSS。
- **云端即时预览**：支持代码 / JSON / CSV 表格 / Markdown / 图片 / HTTP Range 远程 ZIP 浏览与 libmpv 边下边播。
- **双引擎传输**：单文件内置 libcurl流式上传下载，整目录与大文件自动调度 ossutil。
- **多账号管理**：多账号快速切换、Bucket 滚动懒加载、目录收藏（Star）与临时链接生成。

<p align="center">
  <img src="./docs/preview.png" alt="OSSUP 界面预览" width="760">
</p>

## 下载安装

前往 [Releases](https://github.com/libcyz/ossup/releases) 下载对应平台产物即可运行：

- **Windows (x64)**：下载 `ossup-windows-x86_64.zip`，解压后运行 `ossup-gpui.exe`（已内置 `libmpv` 与 `ossutil`）。
- **macOS (Apple Silicon)**：下载 `ossup-macos-arm64.dmg`，拖入「应用程序」（已内置 `libmpv` 与 `ossutil`）；首次打开若提示未签名，执行 `xattr -dr com.apple.quarantine "/Applications/OSSUP.app"`。
- **Linux (x86_64)**：下载 `ossup-linux-x86_64.tar.gz`，解压后运行 `./ossup-gpui`（支持 Wayland / X11；内嵌音视频播放需系统安装 `libmpv`）。

## 本地构建


- **Debian / Ubuntu**
  
  ```bash
  sudo apt-get install -y build-essential cmake ninja-build pkg-config \
    libcurl4-openssl-dev libssl-dev zlib1g-dev libmpv-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libfontconfig1-dev libfreetype-dev libvulkan-dev
  ```
- **Fedora**
  ```bash
  sudo dnf install -y gcc cmake ninja-build pkgconf-pkg-config \
    libcurl-devel openssl-devel zlib-devel mpv-libs-devel \
    libxkbcommon-devel libxkbcommon-x11-devel wayland-devel \
    libxcb-devel fontconfig-devel freetype-devel vulkan-loader-devel
  ```
- **macOS (Homebrew)**
  ```bash
  brew install cmake ninja pkg-config openssl@3 mpv
  export OPENSSL_ROOT_DIR="$(brew --prefix openssl@3)"
  export PKG_CONFIG_PATH="$OPENSSL_ROOT_DIR/lib/pkgconfig:$(brew --prefix)/lib/pkgconfig"
  ```
- **Windows (MSVC + vcpkg)**
  ```powershell
  vcpkg install curl:x64-windows openssl:x64-windows zlib:x64-windows
  $env:CMAKE_TOOLCHAIN_FILE = "$env:VCPKG_ROOT\scripts\buildsystems\vcpkg.cmake"
  $env:VCPKG_TARGET_TRIPLET = "x64-windows"
  ```

</details>

```bash
cmake -S core -B core/build -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build core/build
cargo build --release --manifest-path ui-gpui/Cargo.toml
```

## 参考

- [Spacedrive](https://github.com/spacedriveapp/spacedrive) — 界面布局灵感与文件类型图标（Apache-2.0）

- [GPUI](https://www.gpui.dev/) — Zed 原生 GPU 渲染 UI 框架

- [ossutil](https://github.com/aliyun/ossutil) — 阿里云官方大文件与目录传输工具

  
