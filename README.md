<p align="center">
  <a href="https://github.com/libcyz/ossup/releases">
    <img src="./docs/banner.png" alt="OSSUP" width="100%">
  </a>
</p>

<p align="center">
  <a href="#与-ossbrowser-的不同"><img src="https://img.shields.io/badge/vs-ossbrowser-7ee787?style=flat&labelColor=2e2e34" alt="与 ossbrowser 的不同"></a>
  <a href="#下载安装"><img src="https://img.shields.io/badge/download-Win%20%C2%B7%20macOS%20%C2%B7%20Linux-7ee787?style=flat&labelColor=2e2e34" alt="下载安装"></a>
  <a href="#本地构建"><img src="https://img.shields.io/badge/build-C11%20%2B%20GPUI-7ee787?style=flat&labelColor=2e2e34" alt="本地构建"></a>
  <a href="https://github.com/libcyz/ossup/releases"><img src="https://img.shields.io/badge/releases-GitHub-7ee787?style=flat&labelColor=2e2e34" alt="Releases"></a>
  <a href="#参考"><img src="https://img.shields.io/badge/refs-credits-7ee787?style=flat&labelColor=2e2e34" alt="参考"></a>
</p>

OSSUP 是一个原生跨平台阿里云 OSS 桌面客户端，由核心库 libossup与 GPUI 原生 GPU 渲染界面驱动，支持 Linux 、Windows 与 Macos(由于手边没有mac 的机器 ，mac端暂未进行测试)。

<p align="center">
  <img src="./docs/preview.png" alt="OSSUP 界面预览" width="760">
</p>

## 与 ossbrowser 的不同

1. **长连接复用与 TUN 绕行直连**：纯 C11 核心复用 HTTP/2 与 TCP Keep-Alive 长连接，首次建连后列目录与预览均在进程内完成，没有 `ossutil` 子进程启动开销；默认自动探测物理网卡出口绕过代理直连，避免虚拟网卡二次转发。

2. **OSS 服务端缩略图与滚动懒加载**：浏览图片文件夹时直接通过阿里云 OSS REST API 图片处理参数

   ```
   GET https://<bucket>.<endpoint>/<key>?x-oss-process=image/resize,m_lfit,w_256,h_256
   ```

   获取 256px 缩略图，并配合视口懒加载随窗口滚动按需请求。

3. **HTTP Range 分片预览**：打开 JSON 与文本文件时，通过 HTTP Range 仅取前 128 KB，并从响应头 `Content-Range` 直接解析文件总大小；继续阅读时在此基础上增量追加，大文件同样即点即开。

4. **静默预取与双层内存缓存**：查看小于 256 KB 的文本 / JSON 时，后台线程提前拉取并格式化下一条文件放入内存；默认缓存最近 24 个格式化文本结果与 160 张已解码缩略图，重复切换与回看零网络开销。

5. **GPUI 原生虚拟化渲染**：基于 GPUI 原生 GPU 渲染与虚拟列表，每帧只绘制屏幕可见的几十项条目；摆脱 Electron / WebView 负担，数据从内存读取后直接进入渲染。

> [!TIP]
>
> 当前的libcurl只做了列目录、多格式预览、单文件下载以及 ≤ 100 MB 的单文件流式上传的支持，超过 100 MB 的大文件上传（需要分片并发与断点续传）、整目录递归上传/下载，mkdir 以及 rm，也均直接复用随包内置的 ossutil。

## 下载安装

前往 [Releases](https://github.com/libcyz/ossup/releases) 下载对应平台产物即可运行：

- **Windows (x64)**：下载 `ossup-windows-x86_64.zip`，解压后运行 `ossup-gpui.exe`。
- **Linux (x86_64)**：下载 `ossup-linux-x86_64.tar.gz`，解压后运行 `./ossup-gpui`（支持 Wayland / X11；内嵌音视频播放需系统安装 `libmpv`）。

## 本地构建

<details>
<summary>安装平台构建依赖</summary>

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
    libxkbcommon-devel libxkbcommon-x11-dev wayland-devel \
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
- [GPUI](https://www.gpui.rs/) — Zed 原生 GPU 渲染 UI 框架
- [ossutil](https://github.com/aliyun/ossutil) — 阿里云官方大文件与目录传输工具
