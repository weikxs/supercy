<div align="center">

<img src="design/icons/app-icon.svg" width="128" height="128" alt="Supercy 图标">

# Supercy

**轻量的 macOS 与 Windows 剪贴板管理器，内置截图、标注、贴图和本机文字识别。默认保护隐私：磁盘加密、无需账号、不上云、没有遥测。**

[![CI](https://github.com/weikxs/supercy/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/weikxs/supercy/actions/workflows/ci.yml)
![状态](https://img.shields.io/badge/状态-早期开发-orange)
![macOS](https://img.shields.io/badge/macOS-14%2B-000000?logo=apple&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4)
![Rust](https://img.shields.io/badge/核心-Rust-B7410E?logo=rust&logoColor=white)
![Swift](https://img.shields.io/badge/macOS%20应用-Swift-F05138?logo=swift&logoColor=white)
![许可证](https://img.shields.io/badge/许可证-待定-lightgrey)

[功能](#功能) · [截图](#截图) · [工作原理](#工作原理) · [快捷键](#快捷键) · [安装](#安装) · [开发](#开发) ·
[参与贡献](#参与贡献) · [反馈问题](#反馈问题) · [English](README.md)

</div>

> [!NOTE]
> Supercy 处于**早期开发**阶段，还没有可下载的版本。macOS 应用（剪贴板历史、截图、标注、贴图与识别文字）和具备其中大部分功能的 Windows 托盘应用都能从源码构建，并通过了 CI 里的自动测试；首个版本发布前两者都还要人工试用。它们之间以及与 Linux（X11）外壳之间的局域网同步已完成并通过 CI 测试（CI 中两个 Linux 实例会配对并同步），但还没有在真实设备之间试过。

## 功能

| | |
|---|---|
| 📋 **剪贴板历史** | 文本、富文本、链接、图片和复制的文件。精确、模糊与正则搜索，模糊搜索支持拼音。按最近使用、首次复制或复制次数排序。 |
| ⌨️ **全键盘操作** | 一个全局快捷键打开历史，每个操作都有按键。直接粘贴回刚才使用的应用，可带或不带格式。 |
| 📌 **置顶与片段** | 置顶条目并配专属字母键。地址、签名等常用文字放进有名字的片段分组，与历史分开保存。 |
| ✏️ **编辑与合并** | 粘贴前修改文字；把多条合并成一条（macOS）。 |
| 📸 **截图** | macOS：区域、窗口、单个界面元素或整个屏幕，带放大镜与取色，可不截入桌面图标。Windows 与 Linux（X11）：在定格的屏幕上拖出区域。 |
| 🖍️ **标注** | 矩形、椭圆、直线、箭头、画笔、荧光笔、文字、序号、马赛克与模糊，可选择、擦除、裁剪、撤销与重做。用编辑器做出的图片会保留其中的图形，之后还能再改。 |
| 🖼️ **贴图** | 把截图或历史里的图片浮在其他窗口之上，可拖动、缩放、复制或关闭。macOS 上还能旋转、调透明度、让点击穿透，并把文字贴成卡片。 |
| 🔤 **识别文字** | 复制截图、贴图或历史图片中的文字。中英文，由系统在本机识别（macOS 与 Windows；Linux 版暂不支持）。 |
| 🔒 **默认保护隐私** | 密码管理器标记为隐藏或临时的内容一律不保存；可忽略指定应用；敏感条目自动过期；历史在磁盘上加密，密钥放在系统密钥库。 |
| 🪶 **轻** | 原生应用（macOS 用 SwiftUI/AppKit，Windows 用 Win32），不用网页视图。目标：内存不超过 30 MB，空闲时不占 CPU（尚未在发布版上实测）。 |
| 🔄 **同步** | 在局域网内你自己的 Mac、Windows 电脑与 Linux（X11）电脑之间同步，端到端加密，用二维码或一次性码配对并核对校验码。只在你批准的网络上同步；删除可在 7 天内恢复；敏感条目不会离开本机。不需要服务器。 |

Supercy 唯一的联网请求是你自己点 **检查更新** 时发出的那一次。

## 截图

由 CI 用应用的真实窗口渲染，只用演示数据（手动运行的 **Screenshots** 工作流）；macOS 截图随你的浅色或深色外观切换。

### macOS

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-history-dark.png">
  <img src="docs/images/macos-history-light.png" alt="macOS 历史面板，含演示条目">
</picture>

历史面板：带字母键的置顶条目、链接、带缩略图的图片，以及所选条目的详情。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-search-dark.png">
  <img src="docs/images/macos-search-light.png" alt="在 macOS 历史中按拼音首字母搜索">
</picture>

模糊搜索支持拼音：输入 `hyjy` 找到「会议纪要」。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-editor-dark.png">
  <img src="docs/images/macos-editor-light.png" alt="macOS 标注编辑器，含演示图形">
</picture>

标注编辑器：矩形、箭头、序号、文字、荧光笔、椭圆和马赛克，都可以继续修改。

<table>
  <tr>
    <td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/macos-settings-dark.png">
  <img src="docs/images/macos-settings-light.png" alt="macOS 设置的通用页">
</picture></td>
    <td width="50%"><img src="docs/images/macos-pin.png" alt="贴在屏幕上的文字卡片"></td>
  </tr>
  <tr>
    <td>设置的通用页。</td>
    <td>把文字贴到屏幕上成为卡片。</td>
  </tr>
</table>

### Windows

<table>
  <tr>
    <td width="50%"><img src="docs/images/windows-history.png" alt="Windows 历史窗口，含演示条目"></td>
    <td width="50%"><img src="docs/images/windows-search.png" alt="在 Windows 历史中按拼音首字母搜索"></td>
  </tr>
  <tr>
    <td>Windows 历史窗口，列表旁显示所选条目的文字。</td>
    <td>Windows 上同样的拼音搜索。</td>
  </tr>
  <tr>
    <td><img src="docs/images/windows-editor.png" alt="Windows 标注编辑器，含演示图形"></td>
    <td><img src="docs/images/windows-pin.png" alt="在 Windows 上贴到屏幕的标注图片"></td>
  </tr>
  <tr>
    <td>Windows 上的标注编辑器。</td>
    <td>标注后的图片贴在屏幕上。</td>
  </tr>
</table>

## 工作原理

所有规则都在一个 Rust 核心里；每个平台一个很薄的原生应用，只负责和系统打交道、绘制界面。

```mermaid
flowchart TB
    subgraph apps["原生应用"]
        mac["macOS 应用<br/>SwiftUI · AppKit"]
        win["Windows 应用<br/>Rust · Win32"]
    end
    ffi["cy-ffi<br/>核心对外接口（UniFFI）"]
    mac -- "生成的 Swift 绑定" --> ffi
    win -- "直接调用 Rust" --> ffi
    ffi --> engine["cy-engine<br/>采集 · 去重 · 搜索 · 置顶 · 过期"]
    ffi --> annotate["cy-annotate<br/>图形 · 撤销 · 渲染 · 导出"]
    engine --> filter["cy-filter<br/>决定保存什么"]
    engine --> search["cy-search<br/>拼音模糊搜索"]
    engine --> store["cy-store<br/>加密 SQLite"]
    engine --> annotate
    store --> platform["cy-platform<br/>密钥库与时钟"]
    filter & search & store & platform --> model["cy-model<br/>条目 · ID · 指纹"]
```

一次复制会经历什么：

```mermaid
flowchart LR
    copy(["复制了内容"]) --> marked{"标记为隐藏<br/>或临时？"}
    marked -- 是 --> drop1["丢弃：<br/>从不保存"]
    marked -- 否 --> rules{"忽略的应用、类型或规则？<br/>已暂停记录？超过大小上限？"}
    rules -- 是 --> drop2["丢弃"]
    rules -- 否 --> seen{"历史里<br/>已有？"}
    seen -- 是 --> top["移到最前"]
    seen -- 否 --> sensitive["敏感内容<br/>设置过期时间"]
    sensitive --> sealed["加密<br/>（XChaCha20-Poly1305）"]
    sealed --> db[("磁盘上的历史")]
    key["密钥在钥匙串或<br/>凭据管理器"] -.-> sealed
```

## 快捷键

历史窗口里的主要按键；完整列表见应用的设置和菜单。

| 操作 | macOS | Windows |
|---|---|---|
| 打开历史 | ⇧⌘V | Win+Shift+V（被占用时为 Ctrl+Alt+V） |
| 截图 | ⇧⌘2 | Ctrl+Alt+A |
| 粘贴选中的条目 | ⏎ | Enter |
| 以纯文本粘贴 | ⌥⇧⏎ | Shift+Enter（与默认方式互换） |
| 只复制不粘贴 | ⌥⏎ | Ctrl+Enter |
| 选择第 1–9 条 | ⌘1 … ⌘9 | Ctrl+1 … Ctrl+9 |
| 置顶或取消置顶 | ⌥P | Alt+P |
| 把图片贴到屏幕（macOS 也可贴文字） | ⌥T | Alt+T |
| 标注图片（macOS 也可在粘贴前改文字） | ⌘E | Ctrl+E |
| 复制图片中的文字 | ⇧⌘C | Ctrl+Shift+C |
| 加入片段 | ⌘D | Alt+D |
| 在历史与片段分组间切换 | ⌘[ ⌘] | Ctrl+[ Ctrl+] |
| 删除选中的条目 | ⌥⌫ | Alt+Backspace |

## 平台

| 平台 | 状态 |
|---|---|
| macOS 14 或更新版本，Apple 芯片 | 菜单栏应用：以上全部功能 |
| Windows 10 与 11，64 位 | 托盘应用：历史、搜索与粘贴、片段、区域截图、标注编辑器、贴图、识别文字和同步 |
| Linux（Arch Linux，X11） | 托盘应用，含历史、搜索和粘贴、图片缩略图与预览、片段、区域截图、标注编辑器、贴图，以及同步；暂无识别文字 |
| iOS 与 Android | 最后做；只能手动发送和接收，因为系统不允许应用在后台读取剪贴板 |

## 路线图

| 版本 | 内容 | 状态 |
|---|---|---|
| 0.1 | 剪贴板历史，完整的核心功能 | 已完成，待人工试用 |
| 0.2 | 截图、标注与贴图 | 已完成，待人工试用 |
| 0.3 | 片段、粘贴前编辑、合并、识别文字、文件引用 | 已完成，待人工试用 |
| 0.4 | 局域网内自己的设备之间同步 | 已完成，待人工试用 |
| 1.0 | 发布：实测资源占用、隐私审计 | 未开始 |

## 安装

各版本发布在 [Releases 页面](https://github.com/weikxs/supercy/releases)，由 GitHub Actions 从本仓库构建：适用于 macOS 14（Sonoma）或更新版本、Apple 芯片 Mac 的磁盘映像，适用于 64 位 Windows 10 和 11 的安装程序，以及 Arch Linux（X11）的软件包。

### 安装脚本，全自动

```sh
curl -fsSL https://raw.githubusercontent.com/weikxs/supercy/main/install.sh | sh
```

脚本会下载磁盘映像，用该版本的 `checksums.txt` 校验，然后把 `Supercy.app` 复制到 `/Applications`（或 `~/Applications`），不会出现“从互联网下载”的提示。除此之外不做任何改动。再运行一次即可升级。选项写在 `sh -s --` 之后，例如 `sh -s -- --version v0.1.0`：

| 选项 | 含义 |
|---|---|
| `--version <tag>` | 安装指定版本，而不是最新版 |
| `--dir <folder>` | `Supercy.app` 的安装位置 |

### Homebrew

```sh
brew install --cask weikxs/tap/supercy
brew upgrade --cask supercy            # 以后升级
```

### 磁盘映像

从[最新版本](https://github.com/weikxs/supercy/releases/latest)下载 `supercy_<version>_darwin_arm64.dmg`（Apple 芯片），并用 `checksums.txt` 校验（`shasum -a 256 -c checksums.txt --ignore-missing`）。

macOS 应用没有经过 Apple 签名或公证。安装脚本和 Homebrew 会替你处理。如果你自己安装磁盘映像，请先打开一次 Supercy，再到“系统设置 → 隐私与安全性”中选择**仍要打开**，然后重新打开；也可以运行 `xattr -dr com.apple.quarantine /Applications/Supercy.app`。详见 [SECURITY.md](SECURITY.md#release-packages-and-macos)（英文）。

为了把内容直接粘贴回刚才使用的应用，Supercy 会请求“辅助功能”权限（系统设置 → 隐私与安全性 → 辅助功能）。

### Windows

1. 从[最新版本](https://github.com/weikxs/supercy/releases/latest)下载 `supercy_<version>_windows_amd64-setup.exe`，在 PowerShell 中校验：`Get-FileHash supercy_<version>_windows_amd64-setup.exe` 的结果必须与 `checksums.txt` 中对应的一行一致。
2. 运行它。它只为当前用户安装（不需要管理员权限），装到 `%LOCALAPPDATA%\Programs\Supercy`，并在开始菜单添加快捷方式。安装程序没有签名：SmartScreen 提示“已保护你的电脑”时，选择**更多信息**，再选**仍要运行**。运行新版本的安装程序即可升级。
3. Supercy 待在通知区域。Win+Shift+V 打开历史（该快捷键被其他应用占用时改用 Ctrl+Alt+V），Ctrl+Alt+A 截图；在托盘菜单里可以打开**随 Windows 启动**。

历史加密保存在 `%APPDATA%\Supercy`，密钥以 `Supercy/...` 的名字存在 Windows 凭据管理器中。要移除 Supercy，先退出程序，再到“设置 → 应用”中卸载；历史和密钥会保留，直到你删除该文件夹和这些凭据。

### Linux（Arch Linux，X11）

从[最新版本](https://github.com/weikxs/supercy/releases/latest)下载 `supercy_<version>_linux_amd64.pkg.tar.zst`，用 `checksums.txt` 校验（`sha256sum --ignore-missing -c checksums.txt`）后安装：

```sh
sudo pacman -U ./supercy_<version>_linux_amd64.pkg.tar.zst
```

也可以从本仓库的克隆自己构建（Rust 来自 `rustup` 或 `rust`）：`cd packaging/arch && makepkg -si`。`sudo pacman -R supercy` 可卸载，历史会保留。

然后从应用菜单启动 **Supercy**。它需要 X11 会话（在 Wayland 下会提示后退出），还需要一个正在运行且已解锁的 Secret Service（如 GNOME Keyring、KWallet 或 KeePassXC）来保存加密历史的密钥；没有的话 Supercy 不会启动，而不是把密钥存进文件。Super+Shift+V 打开历史（该快捷键被其他应用占用时改用 Ctrl+Alt+V）。托盘图标需要 StatusNotifierItem 宿主（KDE、Xfce、Cinnamon、MATE；GNOME 需装 AppIndicator 扩展）。历史保存在 `~/.local/share/supercy`，外壳偏好在 `~/.config/supercy/preferences.conf`（例如终端用户可设 `paste_keys = ctrl+shift+v`），托盘菜单可开启 **登录时启动**。历史窗口沿用 Windows 的按键：Alt+D 把选中的文本加入片段，Ctrl+[ 和 Ctrl+] 在历史与各片段分组之间切换，Alt+I 不再记录选中条目来源的应用（在 **偏好设置 → 忽略的应用** 中可恢复记录）。

截图与 Windows 上相同：按 Ctrl+Alt+A 或点托盘菜单的 **截图** 定格屏幕，拖出的区域会被复制；按住 Shift 则贴到屏幕上，按住 Alt 则保存为文件，按住 Ctrl+Shift 则在标注编辑器中打开（回车截取整个屏幕，Esc 取消）。编辑器的工具与按键和 Windows 相同；贴图浮在其他窗口之上（拖动可移动，滚轮缩放，Esc 或双击关闭，右键可复制、另存为或关闭）。在历史窗口中，Alt+T 把选中的图片贴到屏幕上，Ctrl+E 在编辑器中打开它。Linux 版暂时不能识别文字。有些窗口管理器用 Alt 加拖动来移动窗口，这时请在编辑器里用 Ctrl+S 保存。

同步与 Windows 上相同，在托盘菜单的 **同步** 子菜单中操作：**添加设备…** 显示二维码和配对码，**加入设备…** 输入另一台设备的配对码，**设备…** 列出组内设备。网络以默认网关的硬件地址识别，NetworkManager 运行时再加上 Wi-Fi 名称；只保存它们的带密钥哈希。发现设备使用 mDNS（UDP 5353 端口），会话使用随机 TCP 端口：如果开着防火墙（`ufw`、`firewalld`），请放行 mDNS 和来自局域网的入站 TCP，同步才能连上。

### 卸载（macOS）

退出 Supercy，然后删除 `Supercy.app`（或运行 `brew uninstall --cask supercy`）。你的历史仍保存在 `~/Library/Application Support/Supercy`，密钥在登录钥匙串中（`io.github.weikxs.Supercy`）；要彻底清除，请把两者都删除。

## 开发

核心用 Rust 编写（`crates/`），每个平台一个很薄的原生外壳（`apps/`，从里程碑 M3 开始）。

| Crate | 作用 |
|---|---|
| `cy-model` | 历史条目、表示形式、ID、混合逻辑时钟、内容指纹 |
| `cy-filter` | 决定保存什么：隐藏/临时标记、忽略应用、大小上限、敏感内容 |
| `cy-search` | 内存中的模糊搜索，支持拼音 |
| `cy-store` | 加密的 SQLite 历史（XChaCha20-Poly1305，密钥在系统钥匙串） |
| `cy-platform` | 钥匙串与时钟的 trait，及测试用的内存实现 |
| `cy-engine` | 核心服务：采集、去重、存储、搜索、置顶、过期；不起线程和计时器 |
| `cy-annotate` | 标注编辑器的核心：图形、撤销与重做、渲染与导出 |
| `cy-link` | 局域网内的设备配对：设备身份、签名的组成员关系、配对窗口与配对码、Noise 加密通道和 mDNS 发现；以及已配对设备之间常驻的同步会话，只在批准的网络上运行 |
| `cy-sync` | 历史同步规则，纯逻辑、不做 I/O：签名的操作及其严格的 CBOR 格式、对收到内容的检查、富文本净化、合并、预算与补齐 |
| `cy-ffi` | 供各平台应用调用的引擎与编辑器接口（UniFFI）；Swift 绑定提交在 `bindings/swift` |
| `cy-bindgen` | 生成 Swift 绑定（在 Docker 中运行） |

所有检查都在 Linux 容器里运行，不在你的电脑上编译或安装任何东西：

```sh
make hooks     # 启用仓库自带的 git 钩子
make ci        # 每个拉取请求上 CI 运行的内容：隐私、Xcode 工程，以及下面的 test 和 cover
make check     # 全部检查：make ci、bench 和 fuzz；每次提交拉取请求前运行
make privacy   # 检查没有本地路径、密钥或真实身份信息
make test      # 在 Docker 中运行 fmt、clippy -D warnings、cargo deny、cargo audit、测试和绑定检查
make bench     # 搜索速度与内存预算（release 构建）
make cover     # 行覆盖率，至少 80%
make fuzz      # 对解析器和采集过滤器做模糊测试（nightly 容器）
```

macOS 应用（`apps/macos`，Xcode 工程由 `make macos-project` 生成）在 Mac 上构建和测试，隔离在 `/tmp/supercy`：

```sh
make macos-test      # 构建 Rust 库和应用，运行单元测试
make macos-screenshots   # README 截图：真实窗口、演示数据，输出到 OUT（/tmp/supercy-screenshots）
make macos-measure   # 空闲内存与 CPU，使用内存中的剪贴板（不会读取你的剪贴板）
make macos-app       # 把 Supercy.app 构建到 /tmp/supercy-build
```

运行构建出的应用会把你真实的剪贴板记录到 `~/Library/Application Support/Supercy`（加密），密钥保存在登录钥匙串中。如果不想这样，可以用试用模式：它像正式应用一样读取真实剪贴板、注册 ⇧⌘V，但所有东西都放在 `/tmp/supercy`，密钥只在内存中，也不注册登录项：

```sh
make macos-trial         # 需要时先构建，然后启动试用（每次启动都从空历史开始）
make macos-trial-clean   # 退出试用并删除 /tmp/supercy
```

Windows 应用（`apps/windows`，Rust 与 Win32）直接使用核心。与平台无关的部分由 `make test` 测试；Windows 上的构建、Clippy 和测试在 CI 的 `windows` 任务中运行。`supercy.exe --screenshots <目录>` 会在临时的演示历史上把各个窗口画成 PNG 文件后退出，不碰你的数据、剪贴板和凭据管理器。

Linux 应用（`apps/linux`，Rust、GTK 4 与 X11）同样如此：与平台无关的部分由 `make test` 在不装 GTK 的情况下测试；启用 `gui` 特性后的 Clippy、测试、在 Xvfb 下配合临时密钥环的无头冒烟测试、两个实例配对并同步的同步测试以及 `makepkg`，都在 CI 的 `linux` 任务中于 Arch Linux 上运行。

图标以 SVG 绘制在 `design/icons`，在容器中渲染（`scripts/docker-test.sh icons`），说明见 [docs/design/icons.md](docs/design/icons.md)。

### 持续集成与发布

- **拉取请求：** CI 的 `check` 任务在 Linux 上直接运行 `make ci`，所用的 `scripts/check.sh` 与你电脑上容器里运行的是同一个脚本；`windows` 任务在 Windows 上构建并测试 Windows 应用；`linux` 任务在 Arch Linux 上构建、测试、冒烟测试并打包 Linux 应用。只改文档时只运行隐私检查。
- **`main` 受保护：** 只能通过拉取请求合入，以 squash 方式合并，且 `check` 任务必须通过。任何人都不能绕过，维护者也一样。
- **完整运行**（Actions → Full → Run workflow，发布前手动启动）：CI 的全部检查、性能预算、模糊测试、macOS 应用的构建与单元测试，以及三种发布包的构建、安装与启动。
- **截图**（Actions → Screenshots → Run workflow）：用演示数据渲染两个应用的窗口，PNG 文件保存为 `readme-screenshots` 构件，供 `docs/images` 使用。修改截图代码的拉取请求也会运行它；它不是必需检查。
- **发布：** 推送标签 `vX.Y.Z` 后，先检查版本号和发布说明（`.github/release-notes/vX.Y.Z.md`），运行全部检查，构建 macOS 磁盘映像（Apple 芯片）、Windows 安装程序和 Arch Linux 软件包，在全新的机器上逐个安装并启动，全部通过后才连同 `checksums.txt` 一起发布。

参与开发前请先阅读 [docs/development/standards.md](docs/development/standards.md)（英文）。

## 参与贡献

欢迎贡献。简要流程：

1. **先讨论。** 做新功能或较大改动前，先开 issue 或在已有 issue 下留言，等维护者回复；修 bug 和改文档可以直接提拉取请求，并关联对应 issue。
2. **准备环境：** 运行 `make hooks`；所有 Rust 检查都在容器里运行（`make ci`、`make check`）。
3. **先写测试，** 规则放在 Rust 核心里，中英文文字同步更新。
4. **提交信息** 遵循 [Conventional Commits](https://www.conventionalcommits.org/)（如 `feat(core): …`），标题不超过 72 个字符，不加工具署名。
5. **按模板提交拉取请求。** CI 的 `check` 和 `windows` 任务必须通过，所有评审对话必须解决；由维护者以 squash 方式合并。

完整规则见[贡献指南](CONTRIBUTING.zh-CN.md)和 [docs/development/standards.md](docs/development/standards.md)（英文）。所有参与者都须遵守[行为准则](CODE_OF_CONDUCT.md)（英文）。重要变更记录在[变更日志](CHANGELOG.md)中。

## 反馈问题

| 你想要 | 去哪里 |
|---|---|
| 报告 bug | [Bug report](https://github.com/weikxs/supercy/issues/new?template=bug_report.yml) |
| 建议新功能 | [Feature request](https://github.com/weikxs/supercy/issues/new?template=feature_request.yml) |
| 提问 | [Question](https://github.com/weikxs/supercy/issues/new?template=question.yml) |
| 报告安全漏洞 | [私密安全通报](https://github.com/weikxs/supercy/security/advisories/new)，不要开公开 issue |

请先搜索[已有 issue](https://github.com/weikxs/supercy/issues?q=is%3Aissue)。写明平台与系统版本、Supercy 版本，以及编号的复现步骤。**不要贴真实的剪贴板内容**，正文、日志和截图里都不要：issue 是公开的。请用 `Hello from Supercy` 这样的演示文字代替。详见[贡献指南](CONTRIBUTING.zh-CN.md#反馈问题或提问)。

## 安全

Supercy 能看到你复制的所有内容。请按 [SECURITY.md](SECURITY.md)（英文）的说明私下报告漏洞，不要发到公开 issue。

## 许可证

尚未选定。在加入许可证之前保留所有权利（见 [LICENSE](LICENSE)）。
