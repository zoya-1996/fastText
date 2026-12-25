<div align="center">

<img src="docs/images/icon.png" width="112" height="112" alt="fastText 的图标">

# fastText

**快的 Markdown 编辑器。** 用 Rust 和 [GPUI](https://www.gpui.rs) 写成，界面、编辑器和预览都由 GPU 直接绘制，不嵌入网页。

[下载](https://github.com/zoya-1996/fastText/releases) · [使用说明](docs/guide.md) · [参与开发](CONTRIBUTING.md) · [架构说明](docs/architecture.md)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-dark.png">
  <img src="docs/images/screenshot-light.png" alt="fastText 的即时渲染：左边是大纲，正在编辑的那一段垫着一层彩虹色、显出它的 Markdown 源码，其余部分保持排版后的样子">
</picture>

## 特点

- **即时渲染**：写和看在同一个地方。整篇文档按排版后的样子显示，点到哪一段，那一段就地显出它的 Markdown 标记，光标离开后重新渲染。点哪里光标就在哪里，没有“进入编辑”这一步。
- **表格按单元格编辑**：表格始终是表格，点哪一格就编辑哪一格；增删行列、对齐的按钮就在表格旁边。
- **快**：用 Rust 写，GPU 直接绘制，没有网页。在开发用的 Apple Silicon Mac 上，426 KB 的长文档里用方向键换一块约 4 毫秒，打一个字约 1.2 毫秒。
- **文件就是文档**：本地的 `.md` 文件，没有私有格式、数据库和账号。粘贴的图片默认存在文档旁边，可以和文档一起搬走。
- **排版**：标题层级、代码高亮（约 40 种语言）、数学公式、GitHub 提示块、脚注、任务列表，浅色和深色主题。
- **顺手的地方**：源码、并排、仅预览三种视图，文件夹和多标签页，在文件夹里搜索，`/` 菜单，查找替换，可以改的快捷键，壁纸。
- **可选的 AI**：用你自己的密钥让模型解释、总结、翻译文档或回答问题，支持 DeepSeek、通义千问、Kimi、豆包、OpenAI、Claude、Gemini 等十几家，以及本机的 Ollama 和 LM Studio。回答只显示在面板里，不改你的文档。
- **可选的飞书**：把文档推送到你自己的飞书空间，再推送只更新改过的段落；飞书上的改动可以手动拉回来。

AI 和飞书都要在设置里填好才会出现，不设置就不联网，也不占启动时间。

## 下载

在 [Releases](https://github.com/zoya-1996/fastText/releases) 页面下载：

| 系统 | 文件 | 状态 |
| --- | --- | --- |
| macOS 15 及以上（Apple Silicon 和 Intel） | `fastText-版本-macos-universal.zip` | 支持 |
| Windows（x64） | `fastText-版本-windows-x64.zip` | 试验 |
| Linux（x86_64） | `fastText-版本-linux-x86_64.tar.gz` | 试验 |

- macOS 的包没有 Apple 的开发者签名，第一次打开会被系统拦下，需要在“系统设置 → 隐私与安全性”里点“仍要打开”。
- Windows 和 Linux 的包能构建出来，但还没有人在上面真正用过：菜单栏、设置文件的位置等还是按 macOS 写的。还没适配的地方列在 [AGENTS.md](AGENTS.md) 里，欢迎在这两个系统上试用后提 issue。

## 从源码构建

需要 [Rust](https://rustup.rs)（用 1.100 构建和测试）和 C++ 编译器（视频解码器 OpenH264 从源码编译）；macOS 上装好 Xcode 命令行工具就够了。

```sh
git clone https://github.com/zoya-1996/fastText.git
cd fastText
cargo run --release        # 运行
scripts/bundle-macos.sh    # 打包成 dist/fastText.app
```

Windows 和 Linux 上要装什么、国内的 crate 镜像、测试和截图工具，见[参与开发](CONTRIBUTING.md)。

## 使用

完整的说明在[使用说明](docs/guide.md)里：每个功能怎么用、全部快捷键、设置、已知限制。fastText 认得哪些 Markdown 写法，见[语法速览](docs/examples/语法速览.md)（应用里“帮助”菜单也能打开）。

常用的快捷键（Windows 和 Linux 上 `⌘` 换成 `Ctrl`）：

| 操作 | 快捷键 |
| --- | --- |
| 新建 / 打开文件 / 打开文件夹 | `⌘N` / `⌘O` / `⇧⌘O` |
| 保存 | `⌘S` |
| 在即时渲染与源码之间切换 | `⌘/` |
| 显示或隐藏侧边栏 | `⌘\` |
| 在当前文档里查找 / 在文件夹里搜索 | `⌘F` / `⇧⌘F` |
| 加粗 / 斜体 / 链接 | `⌘B` / `⌘I` / `⌘K` |
| 选中这一段 / 全选 | `⌘L` / `⌘A` |
| 设置 / AI 面板 | `⌘,` / `⌘J` |

在一行的开头输入 `/`，可以插入标题、列表、表格、代码块、公式等。

## 参与开发

欢迎提 issue 和 pull request。动手之前请读：

- [CONTRIBUTING.md](CONTRIBUTING.md)：构建、测试、截图检查、打包发布。
- [AGENTS.md](AGENTS.md)：开发约定，给人和 AI 编程助手共用：产品边界、模块的依赖方向、用 GPUI 踩过的坑、哪些事必须在真机上确认。
- [架构说明](docs/architecture.md)：模块怎么分，即时渲染、表格、滚动同步怎么做，以及为什么这样做。

## 许可证

fastText 以 [MIT 许可证](LICENSE)发布。`vendor/` 里改过的两个 gpui-kit 组件仍按它们原来的 Apache-2.0，许可证在各自的目录里。

## 致谢

- [GPUI](https://www.gpui.rs)（Apache-2.0，Zed Industries）：用 GPU 绘制的界面框架，来自 [Zed](https://zed.dev) 编辑器。
- [gpui-kit](https://github.com/longbridge/gpui-kit)（Apache-2.0）：界面组件、代码编辑器和 Markdown 渲染。其中 `gpui-base` 和 `gpui-component` 两个包在 `vendor/` 里有一份改过几处的拷贝（为了性能：高亮规则只编译一次、预览只排看得见的块），改了什么见 `vendor/README.md`，许可证随包附在各自的目录里。
- [OpenH264](https://github.com/cisco/openh264)（BSD-2-Clause，Cisco）经由 [openh264-rs](https://github.com/ralfbiedert/openh264-rs)：H.264 解码，从源码编译进应用，所以构建需要 C++ 编译器。H.264 是有专利的格式：Cisco 只为它自己发布的二进制文件承担专利费，从源码编译的不在其内。自己用和小范围分发一般不涉及，大规模商业分发之前需要自行确认。
- [re_mp4](https://github.com/rerun-io/re_mp4)（MIT）：读 MP4 文件。
- [RaTeX](https://crates.io/crates/ratex-svg)（MIT）：数学公式排版。
- [similar](https://github.com/mitsuhiko/similar)（Apache-2.0）：从飞书拉回改动时逐行对比；gpui-kit 的对比视图本来就用它，应用里原本就有。
- [Lucide](https://lucide.dev)（ISC）：图标。

fastText 最早是用 Swift / AppKit 写的，2026 年 11 月改用 Rust 重写；Swift 的版本在 Git 历史里（`dc2914f` 之前的提交）。
