# fastText 宣传网站

一页静态网站，用 Next.js 写，`next build` 导出成纯 HTML、CSS 和图片（`out/` 目录），放在 Cloudflare Pages 这类静态托管上就能用，不需要服务器。

- 字体用访客系统里的，不加载网络字体；截图是 WebP，每张都有 1 倍和 2 倍两种；视频要滚到才加载，滚出去就暂停。
- 浅色、深色跟着访客的系统设置走，截图和视频也各有一套。
- 版本号在构建时从仓库根目录的 `Cargo.toml` 读。
- 下载按钮指向 GitHub 上最新发布的 Release（`lib/site.ts` 的 `downloadUrl`）。**仓库是私有的话，访客打不开这个链接**，要么把仓库公开，要么把包放到别处、改这个地址。

## 本地预览

```sh
cd site
npm install
npm run dev        # 开发模式，http://localhost:3000
npm run build      # 导出到 out/
```

## 部署到 Cloudflare Pages

在 Cloudflare 控制台：Workers & Pages → 创建 → Pages → 连接到 Git，选这个仓库，然后填：

| 项 | 填什么 |
| :--- | :--- |
| 框架预设 | Next.js (Static HTML Export) |
| 构建命令 | `npm run build` |
| 构建输出目录 | `out` |
| 根目录 | `site` |
| 环境变量 | `NODE_VERSION` = `24` |

以后往这个分支推送，Cloudflare 会自动重新构建。之后在“自定义域”里绑上自己的域名：`*.pages.dev` 在国内有时打不开，用自己的域名稳一些。

不想连 Git 的话，也可以在本机构建后直接上传：

```sh
cd site
npm run build
npx wrangler pages deploy out --project-name fasttext
```

## 换截图

截图由应用自己的离屏截图工具生成，和真实窗口画出来的一样，不要手动截。界面改了之后重新生成：

```sh
sh site/scripts/make-shots.sh
```

它用 `demo/笔记/` 里的演示文档，在临时目录里把它们放在 `~/笔记` 下，所以标题栏显示的是 `~/笔记`，不会露出真实的路径。每一张用哪篇文档、什么视图、窗口多大，都写在脚本里；首屏和“外观”一节的三张（壁纸、开屏、默认星空）窗口是 1280×800，功能卡片里的是 1024×640（字在网页上看着大一些）。改了某张的窗口大小，要同时改 `app/page.tsx` 里那张 `<Shot>` 的 `points`。

壁纸和开屏用的图片是 `demo/wallpaper.jpg`，换成别的图片再跑一次脚本，网站上的这两张就跟着换。

## 加视频

“外观”一节里的两段开屏动画（`startup`、`sky`）不用录：`make-shots.sh` 让截图工具把动画一帧一帧画出来（`--startup-frames`，每秒 30 帧），再用 ffmpeg 合成视频，所以和应用里播的一模一样。

其余位置的视频没录之前，显示的是截图。录好之后：

1. 每段压成 H.264 的 MP4（静音，每段 2～3 MB 以内），放进 `public/videos/`，名字是 `<名字>-<light|dark>.mp4`。再从第一帧取一张 WebP 当封面，同名放在旁边：

   ```sh
   ffmpeg -i 原片.mov -an -vf "scale=1600:-2,fps=30" -c:v libx264 -crf 26 -preset slow \
       -pix_fmt yuv420p -movflags +faststart public/videos/editing-light.mp4
   ffmpeg -i public/videos/editing-light.mp4 -frames:v 1 first.png
   cwebp -q 86 first.png -o public/videos/editing-light.webp && rm first.png
   ```

   （Homebrew 装的 ffmpeg 不带 WebP 编码器，所以封面先导出 PNG，再用 `cwebp` 转。）

2. 在 `lib/videos.ts` 里登记，比如 `editing: ["light"]`。只录了一种主题的，两种主题下都放它；浅色、深色都录了的写 `["light", "dark"]`。

页面上用到的名字：`hero`（首屏）、`editing`（点哪改哪）、`table`、`picture`、`feishu`，还有 `speed`：“快”那一节平时只有文字，登记了这段视频才会在文字下面放出来。
