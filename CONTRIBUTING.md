# 参与开发

欢迎提 issue 和 pull request。这份文档说怎么构建、测试和打包。写代码之前请先读：

- [AGENTS.md](AGENTS.md)：开发约定，给人和 AI 编程助手共用：产品边界、模块的依赖方向、用 GPUI 踩过的坑、哪些事必须在真机上确认。
- [docs/architecture.md](docs/architecture.md)：模块怎么分、即时渲染怎么做，以及为什么这样做。

## 提交改动之前

- `cargo test` 必须通过。新的行为配上测试；修一个问题，配一个去掉修复就会失败的测试。
- 改了排版、主题或布局，用下面“测试”一节里的截图工具看一眼实际效果，浅色和深色都看。
- 代码注释用英文；界面上的文字、README、使用说明、AGENTS.md 和 `docs/` 用中文。
- 用户看得到的变化（功能、快捷键、设置、已知限制）写进[使用说明](docs/guide.md)。
- 没有实际确认过的事（比如 Windows 上的行为）照实写，不要写成“已验证”。

## 构建与运行

需要较新的稳定版 Rust（用 [rustup](https://rustup.rs) 安装；本仓库用 1.100 构建和测试）和 Xcode 命令行工具。

```sh
cargo run --release                 # 直接运行
cargo run --release -- 笔记.md 文件夹  # 启动时打开文件和文件夹
```

打包成应用：

```sh
scripts/bundle-macos.sh              # 当前机器的架构
scripts/bundle-macos.sh --universal  # arm64 + x86_64
open dist/fastText.app
```

通用二进制需要先安装两个编译目标：`rustup target add aarch64-apple-darwin x86_64-apple-darwin`。

应用使用临时签名，只保证在构建它的机器上运行。分发给其他人需要 Developer ID 签名和公证。

### 在 Windows 和 Linux 上构建

这两个系统上的构建只在 GitHub Actions 里跑过（见下一节），还没有人在上面实际用过这个应用。要装的东西照着 `.github/workflows/package.yml` 里的做：

- **Windows**：Visual Studio 的 C++ 生成工具（MSVC）和 Windows SDK（其中的 `rc.exe` 用来把图标和 GPUI 的 manifest 放进 exe）。有一个依赖要用 NASM 汇编它的加密代码，没有装 NASM 时设置环境变量 `AWS_LC_SYS_PREBUILT_NASM=1`，让它用自带的目标文件。然后 `cargo build --release`。
- **Linux**（Ubuntu 22.04 的包名）：

  ```sh
  sudo apt-get install build-essential clang cmake pkg-config \
      libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
      libx11-xcb-dev libxcb1-dev libfontconfig1-dev libfreetype-dev libvulkan1
  cargo build --release
  ```

### 用 GitHub Actions 打包

`.github/workflows/package.yml` 在 GitHub 上为三个系统各打一个包：

| 系统 | 产物 | 状态 |
| --- | --- | --- |
| macOS | `fastText-版本-macos-universal.zip`，里面是同时支持 Intel 和 Apple Silicon 的 `fastText.app` | 正式支持 |
| Windows | `fastText-版本-windows-x64.zip`，里面是 `fastText.exe` | 试验 |
| Linux | `fastText-版本-linux-x86_64.tar.gz`，里面是可执行文件 `fasttext` | 试验 |

触发方式有两种：

- **推送以 `v` 开头的标签**，例如 `git tag v0.1.0 && git push origin v0.1.0`。标签去掉 `v` 之后必须和 `Cargo.toml` 里的 `version` 一致，否则这次运行会直接报错。打完会在 Releases 页面生成一个**草稿**，检查后手动点发布。
- **在 Actions 页面手动运行**“打包”（Run workflow）。“放进 Releases”默认是勾上的（2026-12-21 起），打完会生成同样的草稿：版本号取 `Cargo.toml` 里的，标签 `v版本号` 由工作流自己打在这次构建的提交上，不用在本地打标签。只想试打一个包时把勾去掉，产物就只在这次运行页面底部的 Artifacts 里，不碰 Releases。这个按钮要等工作流文件进了仓库的默认分支才会出现。

两种方式放进的是同一个草稿。发布之前，同一个版本再跑一次会替换草稿里的文件，手动运行还会把标签挪到新构建的提交上；**发布之后就不再改动**，再跑会在一开始就报错（不用等打完），要发新的包请先把 `Cargo.toml` 里的版本号改大。版本号和要不要放进 Releases 由 `scripts/ci-version.sh` 决定，`cargo test --test ci_version` 检查它在各种运行方式下的回答。

**打出来几个包，草稿里就放几个**（2026-12-30 起）。某个系统没打出来（构建失败，或者 GitHub 的机器一直没排上），草稿里就少它那一个，别的照放；测试没通过、没运行也不拦。草稿的开头会写明缺哪个系统的包、测试怎么样（`scripts/ci-release-note.sh`），补齐后再运行，这一段会自己去掉。以前是测试和 macOS 包都成功才建草稿：有一次 GitHub 的 macOS 机器排不上，这两步被取消，已经打好的 Windows 包哪儿也没去。缺的部分不用整个重来：在那次运行的页面上点 **Re-run jobs → Re-run failed jobs**，只补没成功的，已经打好的包会沿用。草稿里只放这一次运行打出来的包，以前别的提交打的同名包会先删掉，免得一个草稿里混着两个提交的东西。**发布之前看一眼草稿开头有没有这一段。**

草稿不在访客能看到的任何页面上，仓库首页右边的 Releases 一栏也只算发布了的（只有草稿时那里是空的）。所以“发布草稿”这一步把草稿的链接和里面的文件名写在这次运行的 Summary 页上，登录后点它就到。

需要知道的几点：

- Windows 和 Linux 的包还没有经过验证。快捷键在这两个系统上已经换成 `Ctrl`，但菜单用的还是 macOS 的系统菜单栏，设置文件的位置等也还是 macOS 的写法。这两个任务失败不会拦住 macOS 的发布，只是 Release 里少对应的包。
- Windows 的 `fastText.exe` 带应用图标（2026-12-15 起，构建时由 `build.rs` 放进去），任务里的“检查图标”一步确认它在 exe 里。在 Windows 上实际显示得怎样，还没有人看过。
- macOS 的包是临时签名的，从网上下载后第一次打开会被系统拦下，需要在“系统设置 → 隐私与安全性”里点“仍要打开”。要去掉这一步，需要 Apple 的 Developer ID 证书和公证。
- 它不会在每次推送时运行：三个系统各编译一遍，每个要十到十五分钟（2026-12-17 第一次运行时的用时）。

### 依赖下载慢

首次构建要下载约 600 个 crate。访问 crates.io 较慢时可以让 cargo 走镜像，例如把下面的内容存成 `mirror.toml`：

```toml
[source.crates-io]
replace-with = "rsproxy-sparse"

[source.rsproxy-sparse]
registry = "sparse+https://rsproxy.cn/index/"
```

然后用 `cargo --config mirror.toml build --release`，或者 `CARGO_ARGS="--config mirror.toml" scripts/bundle-macos.sh`。打包脚本从 cargo 实际的输出目录取程序，设置了 `CARGO_TARGET_DIR` 也没问题。换源以后已下载的 crate 不会复用，要保持同一种方式。

## 测试

```sh
cargo test
```

包括三类：

- 单元测试：大纲提取、字数统计、格式命令、列表续写、块映射、撤销记录、表格的解析与改写、搜索的匹配与摘录、公式渲染等纯逻辑；AI 的请求拼装（包括不跟随重定向）、流式回答的解析（包括回答被切成任意小块到达、发到一半没了下文的情况）、密钥文件；飞书的请求拼装、回答的解析、令牌什么时候算过期，以及在本机等浏览器回来的那一段（真的开一个端口，真的连上去）；视频的解码顺序、方向和循环线程怎么结束。
- UI 集成测试：在无头窗口里运行真实的工作区，用按键、鼠标和命令驱动。
  - `tests/live.rs`：即时渲染。点击打开一块、输入、回车分段、方向键换块、合并、列表条目、勾选任务、撤销重做、与源码视图互相切换；点正文下方另起一段、焦点；`/` 菜单（包括粘贴的文字不被当成命令）；表格的单元格编辑、按键移动、表格上的增删行列按钮和对齐。
  - `tests/workspace.rs`：输入、保存（包括连续保存的先后、另存为覆盖前的询问、另存为到已打开的文件、另存为还没写完时再保存、只有大小写不同的文件名）、标签页（包括标签栏的位置）、一次关多个标签页（其他、右侧、已保存、全部，以及中途取消）、侧边栏里打开的文档（和文件夹同时显示、从那里关闭、收起）、关闭确认（包括保存期间又输入的内容）、退出（包括保存一个文档时又改了另一个）、系统要求退出时的应答、设置打开时快捷键不穿透、视图切换、主题切换、滚动映射和文件夹搜索。
  - 视频：解码出来的画面顺序和颜色（`src/video.rs` 里的单元测试，用 `tests/fixtures/video/` 里几个 1 KB 的小视频），以及视频做壁纸时真的在往下播、窗口在后台时停住（`tests/workspace.rs`，这几个测试靠真实的时间走，不是模拟的时钟）。
  - `tests/assistant.rs`：AI 面板。服务由测试自己扮演，不走真实网络：设置服务和密钥、对选中的文字和整篇文档发请求、流式显示回答、接着提问、失败与重试（包括第一问失败之后再问仍然带着文档）、停止、超时、Anthropic 的格式、获取模型列表、本机服务、手动改地址时密钥跟着地址走、回答里的图片不联网、并排视图里取后选的那一边。
  - `tests/feishu.rs`：推送到飞书和从飞书拉回。飞书由测试扮演，浏览器也由测试扮演（真的连到应用等着的那个端口）：填应用、登录、拒绝授权、取消等待、推送（上传的内容、导入到哪个文件夹、轮询到完成）、本机图片传到文档里对应的位置（包括带空格的路径、`<img>` 写法、文件找不到、位置对不上、飞书拒收）、令牌过期后自动续上并存下新的、登录失效后回到设置、飞书的各种拒绝怎么说、换了应用就退出登录；拉回：只换飞书改过的行、其余保持原来的写法、不保存且一次撤销、这边推送后改过的行留着、两边改了同一行时留这边并能打开飞书的版本、飞书里新加的图片下载到文档旁边、关掉再打开文档后照样能拉回、长度不变的修改在即时渲染里也看得到、没推送过的文档不拉；再推送：改原来那篇而不新建、只换改过的段落（删和插的位置、转换的内容）、飞书上那篇删了才新建、飞书上有没拉回的改动时先问（取消、先拉回、仍然推送三种回答各走一遍）、改过的段落里的图片传到它的位置、飞书里才有的画板在改动范围里也不删；标题栏只有一个飞书按钮，点开是菜单。
- 打包用到的文件：`tests/icon.rs` 检查应用图标 `.ico` 的结构和尺寸；`tests/ci_version.rs` 检查打包工作流用的 `scripts/ci-version.sh`，看推标签、手动运行（勾没勾“放进 Releases”）、从标签上手动运行时，它给的版本号对不对、该不该放进 Releases。它也检查 `scripts/ci-release-note.sh`：草稿缺包、测试没过时开头写的那一段。

排版和主题用离屏截图检查，它用真实的文字系统和 Metal 渲染器把工作区画成 PNG：

```sh
cargo run --features snapshot --example snapshot -- \
    docs/examples/语法速览.md out.png --mode live --dark --size 1280x860 --scroll 2
```

`--mode` 可以是 `live`、`editor`、`split`、`preview`；`--edit "文字"` 在即时渲染里把含有这段文字的块打开成源码（在表格里是打开那个单元格）；`--zoom N` 放大 N 级；`--toggle-theme` 在窗口显示之后再切换一次主题，用来检查运行中切换的效果；`--tab 另一个.md` 再打开一个文档（可以重复），用来看标签栏；`--sidebar files` 或 `--sidebar outline` 选择侧边栏显示什么；`--search "文字"` 在文档所在的文件夹里搜索，侧边栏显示结果；`--block-style rainbow|starry|plain|off` 选择编辑块的样式，`--block-color "#RRGGBBAA"` 设置编辑块的背景色，`--block-image 图片` 用图片做壁纸，`--picture-strength 0.5` 设置它的浓度，`--choose-block-color` 把调色板打开；`--settings` 打开设置，`--settings-page general|appearance|editor|images|shortcuts|assistant` 打开其中一页；`--table-menu row` 或 `--table-menu column` 打开 `--edit` 所在单元格的行菜单或列菜单；`--startup 1200` 播放启动动画并截取第 1200 毫秒的画面，`--startup-image 图片` 换成自己的画面，`--startup-seconds 6` 设置时长；`--type "文字"` 往 `--edit` 打开的那一块里输入，比如 `--type "/"` 可以看 `/` 菜单；`--assistant` 打开 AI 面板，`--select "文字"` 选中一段文字，`--ask explain|summarize|translate` 或 `--ask "一个问题"` 向工具自己扮演的服务提问并显示一段样例回答（不联网），加 `--ask-fails` 看失败时的样子，`--check-ai` 在设置里点一次“测试连接”（和 `--ask` 一起用），`--settings-page assistant` 看 AI 的设置页；`--feishu-app` 假装已经填好了飞书应用（标题栏里会有推送按钮），`--feishu-pushed` 再假装当前文档推送过（菜单里的“从飞书拉回改动”可以点），`--feishu-menu` 把飞书按钮的菜单打开；`--select-all` 在即时渲染里全选整篇；`--hover-link` 把指针停在即时渲染里第一个链接上，看它的卡片，`--hover-link-to 文字` 停在地址里有这段文字的链接上；`--active` 把窗口当成当前窗口，动图壁纸和动图启动画面只有这样才会动。

## 项目结构

```text
fastText/
├── Cargo.toml
├── LICENSE                # MIT 许可证
├── build.rs               # 在 Windows 上构建时把应用图标放进 fastText.exe
├── src/
│   ├── main.rs            # 命令行入口
│   ├── lib.rs             # 应用启动、窗口、Finder 打开文件
│   ├── actions.rs         # 命令与快捷键
│   ├── menus.rs           # 菜单栏
│   ├── settings.rs        # 持久化的偏好
│   ├── theme.rs           # 浅色与深色主题
│   ├── sky.rs             # 星空：编辑块的样式和启动动画共用
│   ├── terminate.rs       # 系统要求退出时先问未保存的更改
│   ├── video.rs           # 视频：读 MP4、解 H.264、播放，各平台同一套代码
│   ├── pictures.rs        # 放进文档的图片：副本放哪、文档里怎么写、交给上传命令
│   ├── keys.rs            # 密钥文件：AI 的密钥，飞书的应用密钥和登录令牌
│   ├── ai/                # 向模型提问：请求、流式回答的解析、提示词、服务列表
│   ├── feishu/            # 推送到飞书：登录、上传、导入、补传本机图片；拉回：把飞书的块写成 Markdown、下载图片
│   ├── document.rs        # 一个打开的文件：编辑器、预览、读写、修改记录
│   ├── markdown/          # 不依赖界面的 Markdown 分析与编辑
│   ├── preview/           # 排版与扩展（提示块、公式、脚注）
│   ├── live/              # 即时渲染：逐块渲染，就地编辑其中一块
│   └── workspace/         # 窗口根视图：标签页、侧边栏、AI 面板、飞书、滚动同步
├── assets/themes/         # 主题配色
├── assets/icons/          # 自己画的图标（侧边栏的几个）
├── resources/             # Info.plist，应用图标（“疾光 · 光标”：AppIcon.icns 给 macOS，AppIcon.ico 给 Windows，都由 scripts/make-icon.sh 从 scripts/make-icon.swift 生成），fastText.rc（exe 里放什么）
├── scripts/               # 打包与图标生成
├── examples/snapshot.rs   # 离屏截图工具
├── vendor/                # 改过几处的 gpui-kit 组件（gpui-base、gpui-component），见 vendor/README.md
├── tests/                 # UI 集成测试与 Markdown 样例
├── docs/                  # 使用说明（guide.md）、架构说明、示例文档、README 里的图片
└── site/                  # 宣传网站（Next.js 静态导出），截图由 site/scripts/make-shots.sh 用截图工具生成，见 site/README.md
```

模块职责和依赖方向见[架构说明](docs/architecture.md)，开发约定见 [AGENTS.md](AGENTS.md)。
