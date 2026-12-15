# vendor/：改过的 gpui-kit 组件

这里是 gpui-kit 0.11.0 的两个子包，从 crates.io 原样拷来，改了几处，由根目录 `Cargo.toml` 的 `[patch.crates-io]` 换掉 crates.io 上的版本：

| 目录 | 包 | 改了的文件 |
| --- | --- | --- |
| `gpui-component/` | `gpui-component` 0.11.0 | `src/highlighter/highlighter.rs` |
| `gpui-base/` | `gpui-base` 0.11.0 | `src/text/state.rs`、`src/text/inline.rs`、`src/text/editor_host.rs` |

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

## 这两个包自己的测试

- gpui-base：在 `vendor/gpui-base` 里跑 `cargo test --features test-support --lib --tests`（开发依赖要联网下载，慢的话照 README 的“依赖下载慢”只给这一条命令加镜像）。2026-12-14 改完是单元测试 1799 个、集成测试全部通过；只去掉 `measure_all` 时有 3 个失败（缩放字号后的总高度、同样块数的文档换进来后的总高度、`reveal_range` 滚到没排过的块），就是上面后几条修的。
- gpui-component：它的测试要读上游仓库里这个包之外的文件（`assets/`、`themes/`、`examples/`），单独编不起来。它的改动由 fastText 的测试覆盖。

## 升级 gpui-kit 时

1. 把新版本的这两个包从 `~/.cargo/registry/src/*/` 拷进来，覆盖这里的目录（先把这里的改动留一份）。
2. 按上面的说明把每一处改回去：先看新版本是不是已经有了同样的做法，有了就不用再改，并把这里对应的一条删掉。
3. 跑 `cargo test`，尤其是上面列出的三个测试；再照 `docs/architecture.md` 量一遍（`what_the_waits_cost`、`what_a_view_costs_the_first_time`）。
4. 如果三处都不需要了，删掉 `vendor/` 和 `Cargo.toml` 里的 `[patch.crates-io]`。
