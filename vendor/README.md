# vendor/：改过的 gpui-kit 组件

这里是 gpui-kit 0.11.0 的两个子包，从 crates.io 原样拷来，改了几处，由根目录 `Cargo.toml` 的 `[patch.crates-io]` 换掉 crates.io 上的版本：

| 目录 | 包 | 改了的文件 |
| --- | --- | --- |
| `gpui-component/` | `gpui-component` 0.11.0 | `src/highlighter/highlighter.rs`、`src/native_menu/mod.rs` |
| `gpui-base/` | `gpui-base` 0.11.0 | `src/text/state.rs`、`src/text/inline.rs`、`src/text/editor_host.rs`、`src/text/inline_flow.rs` |

其余文件一字未动（`Cargo.toml.orig` 是上游的原始清单，留着对照）。为什么改、改之前和之后各是多少毫秒，见 `docs/architecture.md` 的“性能”一节（2026-12-14）。2026-12-14 看过 0.12.0，这几处和 0.11.0 一样，升级不能代替这些改动。

改过的地方在代码里都标了 `fastText:`，搜这个词就能全部找到。

## gpui-component：高亮规则编译一次，大家共用

`SyntaxHighlighter::build_for_language` 原来每建一个高亮器就用 tree-sitter 把这种语言的查询（highlights、injections、locals）编译一遍，Markdown 里每种代码块的语言（`compute_injection_layers` 里的 `resolve_language`）也是每个高亮器各编各的。编译一次要几毫秒到十几毫秒，而 fastText 每篇文档有一个源码编辑器，即时渲染每打开一块又建一个。

- 新增 `CompiledLanguage`：一种语言编译出来的查询和由它算出的下标，`CompiledLanguage::of` 按“语言名 + 查询源码的哈希”整个进程只编译一次。`SyntaxHighlighter` 的 `query` 从 `Option<Query>` 改成 `Option<Arc<Query>>`，共用同一份。
- `CompiledLanguage::injected`：注入到别的语言里时用的高亮查询，同样只编译一次。
- `Compiled<T>`：每个键一个 `OnceLock`，同一个键只有第一个来要的线程去编译，别的线程等它；不同的键可以同时编译。
- `times_compiled(language)`：同一份查询最多编译了几次，给 fastText 的测试用（`tests/workspace.rs` 的 `the_highlight_rules_of_a_language_are_compiled_once`）。

查询编译完就不再改（`disable_pattern` 在编译时做完），`Query` 是 `Send + Sync`，所以可以跨编辑器、跨线程共用。语言用别的查询重新注册时哈希变了，会另编一份。

## gpui-base：预览只排看得见的块；扩展先于文字给

- `TextViewState::new` 的列表不再 `measure_all`。原来预览第一次显示时把整篇的每一块都排一遍版（426 KB 的文档第一次切到预览 100 ms、分栏 400 ms）。现在只排看得见的和上下 1000 像素以内的；其余的按估算的高度算（`estimate_block_heights`：`estimated_lines` 估出整篇按当前宽度要排几行，非空的每行至少一行，按宽度折行，汉字算一个字宽、其他字符算半个；乘行高，加每块一个段距，再按块平均）。
  - 列表在块数变了被重置、宽度变了的时候会把估算清掉：第一次和重置后当场再给，宽度变了等它稳定一帧再给（拖动改窗口大小时不至于每一帧把看得见的块排两遍），中间请求一帧。
  - 列表把排过的块的高度留作它们的估算。字号或行高变了、或者整篇换成了块的平均高度差一半以上的文字时，这些旧高度就不对了：先 `reset` 列表扔掉它们（滚动位置先记下再放回去），再估。
  - 预览自己的“把某段文字滚进来”（`reveal_range`）：目标块在下面又没排过时，它和它上面的块都只有估算的高度，`scroll_to_reveal_item` 会把它放错地方。改成分两帧：先把它滚到顶上（这一帧它和上面 1000 像素以内的块都排出来），下一帧按真实高度把它放到底边（`reveal_at_bottom`），落点和原来一样。
  - 测试：`tests/workspace.rs` 的 `the_preview_of_a_long_document_lays_out_the_blocks_in_view`。
- `set_markdown_extensions` 从 `pub(crate)` 改成 `pub`。原来只有 `TextView` 元素第一次画的时候才把扩展交给状态，状态发现解析配置变了就把整篇重新解析一遍；文档打开时那一遍（不带扩展）白做，预览在第二遍完成之前显示的是不带扩展的结果（公式、提示块还是原文）。fastText 现在在 `Document::new` 里先给扩展再给文字。测试：`the_preview_is_parsed_once_with_what_it_is_drawn_with`。
- 新增 `revision()`：文字交给解析器的次数，给上面那个测试用。

## gpui-base：告诉宿主指针下面是哪个链接（2026-12-15）

即时渲染在“按下”时就把一块换成源码编辑器（在捕获阶段接管按下，见 `live/pointer.rs`），渲染出来的文字根本看不到这一下。可是按下的是不是链接，只有渲染出来的文字知道：它为了把鼠标换成小手，每次画、每次指针移动都在算指针下面是哪个链接。现在把这个结果记在一个线程局部的格子里（`inline.rs` 的 `note_pointer_link`，连同那段文字的范围，和链接占的整块地方：`link_under` 用文字排版的 `position_for_index` 算出链接从第一行开始的地方到最后一行的底，折成几行的链接是这几行的整块），`editor_host::link_at_pointer(position)` 读出通向哪，`link_bounds_at_pointer(position)` 连同那个矩形一起读：指针在那段文字里才算数，指针离开那段文字就清掉。

为什么不在 fastText 里自己判断：要知道一段渲染好的文字里每个字画在哪，得把每一块的文字几何收集起来（`collect_leaf_geometry`）、再把渲染出来的字换算回源码（这层在 gpui-base 里是 `pub(crate)` 的）。比起这里加的二十几行，那是一大片改动。

用处：一次按下如果是在链接上，块打开、按下结束之后，光标放进那个链接里（`LiveEditor::enter_pressed_link`），链接的卡片随之出来；指针停在链接上时，卡片放在那整块的上方，不盖住链接本身（`live/link.rs`）。测试：`tests/live.rs` 的 `a_press_on_a_link_puts_the_caret_in_it`（去掉这一处，光标落在链接前面）。

## gpui-base：行内代码照文字折行，也可以算作文字的一部分（2026-12-29）

两处，都是为了即时渲染里“一块收起和打开是同一个样子”：打开的那一块是编辑器，行内代码在它里面只是带底色的普通文字。

**一、有行内代码的行，照文字的折法折（`inline_flow.rs`）。** 渲染器排一段有行内代码的文字时（`line_ranges`），把一行放得下的代码当成一个“元素”交给 GPUI 的折行器。折行器不拆元素，还把它和两边的词粘在一起：这一行剩下的地方放不下，代码就整块去下一行，上一行空着；代码很长时空出半行。编辑器里同样的字哪里能折就在哪里折，所以点一下，这一段的行就重排一次。

- 新增 `CodeLineBreaks`：一个硬行里有行内代码（带自己的字体的那种高亮）时，不交给折行器，由它来定每一行在哪结束。做法照编辑器折一行的办法（`input/editor/display_map/text_wrapper.rs` 的 `measured_wrap_ranges`）：`unicode_linebreak` 给出可以折的地方，取放得下的最后一个；宽度用 `ShapedSpans`（这一行实际画出来的宽度，代码按它自己的字体、字号，每一行上的那一截各算一次留白）；一个词比一行还宽，就按字拆，至少放一个字。图片和自定义的行内对象在文字里当一个字母，和折行器里一样，所以它们还是粘着旁边的词。
- 代码和周围的文字是同一种字体时（即时渲染就是这样设的），所有可以折的地方都算，和编辑器折在同一处。
- 代码用的是自己的字体时（预览：等宽），代码里面只取一部分可以折的地方（`code_breaks_at`）：空格后面，和不靠空格分词的文字（中日韩，连同全角标点）旁边。别的地方都是名字、路径、选项中间的标点（`C:` 和 `\tmp`、`--` 和 `amend`），拆开了像两样东西，所以不带空格的英文代码还和以前一样是一整块。
- `fitting_count`：先翻倍再折半地找“前几个放得下”，一行只量十来次。
- 没有行内代码的行不走这条路，一个字节都没变。

**二、和正文一样大、四边不留白的代码，跟整行一起排字（`inline.rs`）。** 渲染器把每一段行内代码单独切出来排字（`text_size_ranges` 按“是不是代码”分段），再垫一个圆角的盒子。单独排字时，代码前后那个字的宽度可能和整行一起排时不一样：收尾的全角括号被排窄了 3 点，后面的字就整体偏了 3 点，而编辑器是整行一起排的。

- 新增 `InlineHighlight::is_boxed_code`：代码的字号和正文不同，或者任何一边有留白（内边距、边框），才算一个“盒子”。`text_size_ranges` 和 `layout_measured_flow` 里原来问“是不是代码”的两处改成问它。
- 不算盒子的代码不再分段，和整行一起排字；也不画盒子，底色留在高亮里，和任何一段带底色的文字一样由文字自己画（一整行高的矩形，编辑器的装饰也是这样画的）。底色取 `TextViewStyle::inline_code` 的那一个，宿主要自己给（默认值是建样式时那套主题的强调色）。
- 渲染器默认的行内代码（0.875 倍字号、左右各 4 点）仍然是盒子，预览不受影响。

为什么不在 fastText 里自己做：一行在哪折、哪几个字一起排，都是渲染器排版时在里面定的，宿主插不进手。fastText 这边能做的只有不把它标成代码，可是渲染器没有“只有底色、不改字色”的行内标记（高亮会把字改成黑或白）。

上游的几个测试写的是“放得下的代码不拆”（`inline_code_near_the_wrap_width_does_not_overflow_the_flow`、`a_period_or_space_after_inline_code_as_wide_as_the_line_stays_on_it`、`long_inline_code_wraps_in_mixed_flow`、`long_inline_code_word_fills_each_line`），用的都是不带空格的英文名字、等宽字体，改了以后照样通过。

测试：

- fastText：`tests/live.rs` 的 `code_in_a_line_is_broken_where_the_text_around_it_is`（去掉 `CodeLineBreaks`，那一段是三行而不是两行）、`what_follows_code_in_a_line_is_where_it_is_written`（代码后面的字，画出来的位置和编辑器里的一样）。
- 第二处在 fastText 的无头测试里看不出来：那里的字宽是假的，没有“前后文不同、宽度就不同”这回事。它由这里新加的单元测试 `text::inline::…::code_that_is_part_of_its_line_is_shaped_with_it` 守着（升级时要连同改动一起搬过去），再加截图逐像素比：`cargo run --features snapshot --example snapshot -- 文档 out.png --mode live --block-style off` 和加上 `--edit "某一块里的字"` 各一张，文档里要有“全角括号后面紧跟行内代码”的一行；没有这一处改动时，括号后面那一截差 3 点。

## gpui-component：菜单可以改由 GPUI 自己画（2026-12-30）

`NativeMenu`（右键菜单、标签上的菜单、文件夹里的菜单）在 macOS 上是系统的 `NSMenu`，在 Windows 上是 Win32 的 `TrackPopupMenuEx`，别的系统上没有系统菜单，退回成组件库自己画的 `PopupMenu`（`native_menu/fallback.rs`）。用哪一种是编译时按系统定死的。

新增 `native_menu::draw_menus(bool)`：打开之后，不管在哪个系统上，`NativeMenu::show` 都走自己画的那一种。开关是按线程记的（`thread_local`）：应用只在主线程上弹菜单；测试各跑在自己的线程上，一个测试打开它不会影响别的。fastText 在 `lib.rs` 的 `init` 里只给 Windows 打开。

为什么：2026-12-30 第一次有人在 Windows 上运行，在即时渲染里点右键，菜单“渲染很慢”，截图里“AI”那个子菜单只有一个空框。`TrackPopupMenuEx` 是在主线程上自己跑的一个消息循环，而且是从 GPUI 的一个任务里调的：它跑着的时候，GPUI 的垂直同步线程照样每一帧让窗口重画（`WM_PAINT`），别的 GPUI 任务一个都不执行；菜单自己的延时和动画靠的是定时器消息，而 Windows 要等没有东西要画了才发定时器消息。点右键会打开那一块，星星要闪 2.6 秒，这期间窗口每帧都在画。这是照 gpui-pre-windows 和 Win32 的规则读出来的原因，没有在 Windows 上量过；改成自己画之后是否就快了，要等真机确认。

为什么不在 fastText 里自己做：弹哪一种菜单是在 `NativeMenu::show` 里按 `cfg` 分的，编辑器的右键菜单又是编辑器自己调的 `show`，宿主插不进去。加的是一个运行时的开关而不是把 Windows 的 `cfg` 改掉：这台 Mac 编译不了 Windows 目标，`cfg(windows)` 里的改动只能等 CI；开关在哪个系统上都编译、都能测。Windows 的那份实现（`native_menu/windows.rs`）没有动，只是不再走到。

自己画的菜单伸不出窗口（系统菜单可以），别的都在：图标、快捷键、子菜单、高亮颜色的圆点。

测试：`tests/live.rs` 的 `the_menu_of_a_block_is_drawn_by_the_app_where_it_is_asked_to`（打开开关后点右键，八项都在窗口里、点“选中这一段”生效、指到“格式”上子菜单打开、点“粗体”生效；去掉 `show` 里的那三行，菜单不在窗口里，测试失败）。看样子用截图工具：`--context-menu 文字 --submenu 格式`。

## 这两个包自己的测试

- gpui-base：在 `vendor/gpui-base` 里跑 `cargo test --features test-support --lib --tests`（开发依赖要联网下载，慢的话照 README 的“依赖下载慢”只给这一条命令加镜像）。2026-12-14 改完是单元测试 1799 个、集成测试全部通过（2026-12-29 加了一个，1800 个，只跑了 `--lib`）；只去掉 `measure_all` 时有 3 个失败（缩放字号后的总高度、同样块数的文档换进来后的总高度、`reveal_range` 滚到没排过的块），就是上面后几条修的。
- gpui-component：它的测试要读上游仓库里这个包之外的文件（`assets/`、`themes/`、`examples/`），单独编不起来。它的改动由 fastText 的测试覆盖。

## 升级 gpui-kit 时

1. 把新版本的这两个包从 `~/.cargo/registry/src/*/` 拷进来，覆盖这里的目录（先把这里的改动留一份）。
2. 按上面的说明把每一处改回去：先看新版本是不是已经有了同样的做法，有了就不用再改，并把这里对应的一条删掉。
3. 跑 `cargo test`，尤其是上面列出的几个测试；再照 `docs/architecture.md` 量一遍（`what_the_waits_cost`、`what_a_view_costs_the_first_time`）。
4. 如果三处都不需要了，删掉 `vendor/` 和 `Cargo.toml` 里的 `[patch.crates-io]`。
