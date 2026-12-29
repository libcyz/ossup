# OSSUP

跨平台原生阿里云 OSS 桌面客户端：**纯 C11 核心库 (`libossup`) + GPUI 原生 GPU 渲染界面**，支持 Linux、macOS 与 Windows。

## 核心特性

- **纯 C11 核心引擎 (`core/`)**：
  - 遵循 Linux Kernel 代码风格，严格 `-Wall -Wextra -Werror -Wshadow -Wconversion` 与 ASan/UBSan 单元测试覆盖（5 套单测全覆盖）。
  - 内置阿里云 OSS V4 / V1 签名、Keep-Alive HTTP/2 直连、流式 XML 解析（`yxml`）。
  - **TUN 绕行直连隧道**：自动探测物理网卡与出口路由，绕过代理/TUN 虚拟网卡直连 OSS。
  - **HTTP Range 远程 ZIP 浏览**：无需整包下载，按需读取 EOCD / Central Directory 并解压单个条目预览。
  - **本地流式代理 + `libmpv` 内嵌播放**：支持云端音视频边下边播、快进与首帧缩略图提取。
  - **双通道传输引擎**：单文件上传/下载走内置 `libcurl` 流式传输（精确字节进度与实时速率），整目录与大文件自动调度 `ossutil` v2。
- **原生 GPUI 桌面端 (`ui-gpui/`)**：
  - 纯黑 Noir 视觉风格、四视图虚拟化列表（Grid / Details / List / Tiles）与视口驱动的图片/视频懒加载缩略图。
  - **多账号快速登录与切换**：点阵世界地图登录页，Bucket 列表按滚动懒加载并做按账号本地缓存。
  - **多格式快速预览**：代码 / JSON（大文件流式格式化与滚动续载）/ CSV 表格 / Markdown / 图片 / 远程 ZIP / 音视频，支持 `←`/`→` 快捷翻页与内容预取。
  - **完整文件操作**：右键菜单、目录收藏（Star 持久化）、临时链接有效期弹窗、原生文件/目录选择器与 Sync 传输队列。

## 目录结构

```text
ossup/
├── core/                         # 纯 C11 核心静态库 (libossup) + CLI + 5 套单元测试
│   ├── CMakeLists.txt
│   ├── include/ossup.h           # 公开 C API
│   ├── src/                      # 配置、签名、HTTP、列目录、预览、远程 ZIP、直连隧道、流代理、播放、传输
│   ├── src/internal/             # 缓冲区与跨平台抽象层 (pal_posix.c / pal_win32.c)
│   ├── cli/main.c                # 命令行验证工具 (ossup_cli)
│   ├── tests/                    # test_phase1 ~ test_phase5
│   └── vendor/                   # cJSON, yxml
├── ui-gpui/                      # GPUI 0.3.0 原生跨平台桌面外壳
│   ├── Cargo.toml
│   ├── build.rs                  # 自动调用 CMake 编译并静态链接 libossup
│   ├── assets/                   # 应用图标 (icon.png / icon.ico)
│   └── src/                      # 主程序、FFI 绑定、侧边栏、文件视图、预览弹窗、登录页、Sync 视图等
├── public/spacedrive/            # Spacedrive (Apache-2.0) 文件类型图标资源
├── binaries/                     # 可选放置本地 ossutil / ossutil.exe（不入库）
└── .github/workflows/release.yml # Linux / macOS / Windows 三端自动构建与发布
```

## 本地构建与测试

### 1. 准备依赖

- **Linux (Debian / Ubuntu)**：
  ```bash
  sudo apt-get install -y build-essential cmake ninja-build pkg-config \
    libcurl4-openssl-dev libssl-dev zlib1g-dev libmpv-dev \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev \
    libfontconfig1-dev libfreetype-dev libvulkan-dev
  ```
- **Linux (Fedora)**：
  ```bash
  sudo dnf install -y gcc cmake ninja-build pkgconf-pkg-config \
    libcurl-devel openssl-devel zlib-devel mpv-libs-devel \
    libxkbcommon-devel libxkbcommon-x11-devel wayland-devel \
    libxcb-devel fontconfig-devel freetype-devel vulkan-loader-devel
  ```
- **macOS (Homebrew)**：
  ```bash
  brew install cmake ninja pkg-config openssl@3 mpv
  export OPENSSL_ROOT_DIR="$(brew --prefix openssl@3)"
  export PKG_CONFIG_PATH="$OPENSSL_ROOT_DIR/lib/pkgconfig:$(brew --prefix)/lib/pkgconfig"
  ```
- **Windows (MSVC + vcpkg)**：
  ```powershell
  vcpkg install curl:x64-windows openssl:x64-windows zlib:x64-windows
  $env:CMAKE_TOOLCHAIN_FILE = "$env:VCPKG_ROOT\scripts\buildsystems\vcpkg.cmake"
  $env:VCPKG_TARGET_TRIPLET = "x64-windows"
  ```
