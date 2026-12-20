# 参与贡献 Supercy

[English](CONTRIBUTING.md)

感谢你的帮助。本页说明如何反馈问题、如何提出改动，以及拉取请求合并前要满足什么。完整的工程规则见
[docs/development/standards.md](docs/development/standards.md)（英文）；两者不一致时，以该规则为准。本页是
[CONTRIBUTING.md](CONTRIBUTING.md) 的翻译，两者同步更新。

> [!IMPORTANT]
> Supercy 还没有选定许可证：保留所有权利（见 [LICENSE](LICENSE)）。你可以阅读源码、反馈问题、提出改动，但开始任何较大的工作之前，请先开 issue，等维护者回复，以免把时间花在无法被接受的改动上。

## 目录

- [基本规则](#基本规则)
- [反馈问题或提问](#反馈问题或提问)
- [提出改动](#提出改动)
- [准备环境](#准备环境)
- [动手修改](#动手修改)
- [提交信息](#提交信息)
- [提交拉取请求](#提交拉取请求)
- [评审与合并](#评审与合并)
- [测试数据](#测试数据)

## 基本规则

- **绝不分享真实的剪贴板内容。** Supercy 能看到用户复制的一切，包括密码、令牌和私人消息。issue 和拉取请求都是公开的。只用演示数据（见[测试数据](#测试数据)）。
- **安全问题绝不公开报告。** 请按 [SECURITY.md](SECURITY.md)（英文）处理。
- **互相尊重。** 所有参与者都须遵守[行为准则](CODE_OF_CONDUCT.md)（英文）。
- **一个 issue 只说一件事，一个拉取请求只做一件事。**

## 反馈问题或提问

在 <https://github.com/weikxs/supercy/issues/new/choose> 新建 issue，选择合适的表单。空白 issue 已关闭，以保证每份反馈都带有处理所需的信息。

| 你想要 | 使用 | 标签 |
|---|---|---|
| 报告与文档不符的行为 | **Bug report** | `bug` |
| 建议新功能或改进 | **Feature request** | `enhancement` |
| 询问某个功能如何工作、是否支持 | **Question** | `question` |
| 报告漏洞，或绕过隐私承诺的方法 | [私密安全通报](https://github.com/weikxs/supercy/security/advisories/new)，**不要开 issue** | — |
| 报告违反行为准则的行为 | 私密安全通报，并注明“Code of Conduct” | — |

开 issue 之前：

1. 搜索[所有 issue，包括已关闭的](https://github.com/weikxs/supercy/issues?q=is%3Aissue)。如果已有 issue 描述了同样的问题，请在其中补充新信息（你的平台、版本、额外步骤），不要另开一个。
2. 确认你用的是最新版本，或 `main` 上的最新提交；问题可能已经修好了。
3. 把问题缩减到仍能复现的最少步骤。

一份好的 bug 报告包含：

- **平台：** macOS 版本与 CPU（Apple 芯片或 Intel），或 Windows 版本（10 或 11，64 位）。
- **Supercy 版本：** macOS 上在“访达 → 应用程序 → Supercy.app → 显示简介”中查看；Windows 上看下载的 zip 文件名里的版本；从源码构建的，给出提交号（`git rev-parse --short HEAD`）。
- **安装方式：** 安装脚本、Homebrew、磁盘映像、Windows zip，或从源码构建。
- **复现步骤：** 使用演示内容，编号书写，从一个明确的初始状态开始。
- **预期结果与实际结果。** 错误信息请原样引用。
- **日志须先处理：** 粘贴前删掉剪贴板内容，把个人路径、应用名和账号名换成占位符。

之后的处理：维护者会给 issue 打标签，可能会追问细节；问题修复、重复或超出范围时会关闭 issue 并说明原因。等待作者回复的 issue 如果长期没有回音，可能会被关闭；补充信息后可以重新打开。

## 提出改动

- **修 bug 和改文档：** 直接提拉取请求，并关联 issue（`Fixes #123`）。错别字之类显而易见的小修改可以不开 issue。
- **新功能、较大的重构和新增依赖：** 先开 **Feature request**，等维护者在 issue 上同意后再动手。产品范围见 [docs/prd/01-prd.md](docs/prd/01-prd.md)；超出范围的功能通常不会被接受。
- 带 `good first issue` 标签的 issue 小而独立；`help wanted` 表示维护者欢迎帮忙。开始做之前请在 issue 下留言，避免两个人做同一件事。

## 准备环境

| 针对 | 需要 |
|---|---|
| Rust 核心（`crates/`）和 Windows 应用中与平台无关的部分 | Docker、Make 和 Bash。所有 Rust 检查都在 Linux 容器里运行，不在你的电脑上编译或安装任何东西 |
| macOS 应用（`apps/macos`） | macOS 14 或更新版本的 Mac、Xcode、Python 3，以及 `rust-toolchain.toml` 指定的 Rust 工具链 |
| Windows 应用（`apps/windows`） | 本地不是必需的：CI 会在 Windows 上构建并测试。若要自己构建：Windows 10 或 11（64 位）、`rust-toolchain.toml` 指定的 Rust 工具链和 MSVC 构建工具 |

```sh
git clone https://github.com/weikxs/supercy.git
cd supercy
make hooks         # 安装 pre-commit 和 commit-msg 钩子
make ci            # 每个拉取请求上 CI 运行的内容
make check         # make ci，再加性能预算和一轮简短的模糊测试
make macos-test    # 在 Mac 上：构建应用并运行单元测试，隔离在 /tmp/supercy
```

在 Windows 上，于仓库根目录运行：`cargo test -p supercy-windows` 和
`cargo clippy -p supercy-windows --all-targets -- -D warnings`。

[README](README.zh-CN.md#开发) 列出了全部目标。你自己构建并运行的 Supercy 会记录真实的剪贴板；在 macOS 上可以改用 `make macos-trial`，所有数据都放在 `/tmp/supercy`。

## 动手修改

1. 从最新的 `main` 建分支：`feat/<主题>`、`fix/<主题>`、`docs/<主题>`、`refactor/<主题>` 等。
2. **先写测试。** 先写一个没有你的改动就会失败的测试，再写让它通过的代码。
3. **规则放在 Rust 核心里。** 保存什么、如何搜索、排序、过期等规则属于 `crates/`，在 Linux 上测试。应用只负责和系统打交道、绘制界面；必须放在应用里的逻辑，放进可测试的部分（macOS 的 `SupercyKit`，Windows 中 `src/win` 以外的模块）。
4. **生成的文件保持同步：**
   - 改了 `cy-ffi` 导出的类型或函数：运行 `make bindings` 并提交 `bindings/swift`；
   - 新增、移动或删除了 Swift 文件：运行 `make macos-project` 并提交 `apps/macos/Supercy.xcodeproj`。
5. **文字保持同步：** 用户能看到的每段文字都要有英文和简体中文；README 描述的行为要同时更新 `README.md` 和 `README.zh-CN.md`；用户能察觉的变化要在 `CHANGELOG.md` 的 **Unreleased** 下加一行。
6. **运行检查：** `make check` 必须通过；改了 macOS 应用还要通过 `make macos-test`。行覆盖率必须保持在 80% 或以上。

## 提交信息

遵循 [Conventional Commits 1.0](https://www.conventionalcommits.org/zh-hans/v1.0.0/)，由 `commit-msg` 钩子检查：

```text
<type>(<scope>): <祈使句摘要，不超过 72 个字符>

<可选正文：改了什么、为什么>
```

| 部分 | 允许的值 |
|---|---|
| 类型 | `feat`、`fix`、`docs`、`refactor`、`test`、`perf`、`build`、`ci`、`chore`、`style`、`revert` |
| 作用域（可选） | 改动的范围，如 `core`、`annotate`、`macos`、`windows`、`deps`、`release`、`readme` |
| 破坏性变更 | 在类型或作用域后加 `!`，并用 `BREAKING CHANGE:` 脚注说明 |

```text
feat(core): match pinyin initials in mixed search
fix(windows): keep the selection when the history window reloads
```

提交的作者只能是你本人：不要加工具或机器人署名（钩子会拒绝）。

## 提交拉取请求

1. 推送分支，向 `main` 提交拉取请求。模板要求填写：
   - **What and why**：改了什么、为什么，以及它关闭的 issue（`Fixes #123`）；
   - **How it was tested**：运行过的命令、手动试用过的平台与版本，以及检查了什么；
   - **Use of AI**：如有，哪一部分由 AI 工具编写；
   - 检查清单：只勾选属实的项目。
2. 准备好评审之前保持为草稿：草稿不运行 CI，标记为可评审后才开始。
3. 保持拉取请求聚焦。无关的修复、重构或格式调整请另开拉取请求。

## 评审与合并

- **必须通过的检查：** CI 的 `check` 任务（隐私、格式、Clippy、依赖与安全审计、测试、绑定、覆盖率）必须通过。在 Windows 上构建并测试 Windows 应用的 `windows` 任务也必须通过。对于较大的改动，维护者可能在合并前另外启动 **Full** 工作流（macOS 应用构建与测试、性能预算、模糊测试、发布构建）。
- **评审：** 每个拉取请求都由维护者评审。合并前所有评审对话都必须解决。评审之后再推送，会使该评审失效。
- **合并：** 只由维护者合并，且一律使用 squash，使 `main` 保持线性历史；拉取请求的标题会成为提交标题，因此它也必须符合提交信息规则。任何人（包括维护者）都不能直接推送或强制推送 `main`。
- 作者长期没有回应的拉取请求可能会被关闭，之后可以重新打开。

## 测试数据

只用演示数据：

| 类型 | 使用 |
|---|---|
| 文本 | `Hello from Supercy` |
| 主机与链接 | `example.com`、`https://example.com/demo` |
| 账号 | `demo@example.com` |
| 应用 | `com.example.editor`、`demo-editor.exe` |
| 路径 | macOS 上用 `~/Documents/…`，Windows 上用 `D:\Reports\…` |
| 密钥 | 在测试中生成，如 `demo-password-123` |

测试从不读取真实的剪贴板、钥匙串、凭据管理器或数据文件夹。**绝不要把真实的剪贴板内容、账号、令牌或个人路径放进仓库、issue 或拉取请求。** `make privacy` 能拦下常见情况，但无法拦下所有情况：推送前请自己检查一遍改动。
