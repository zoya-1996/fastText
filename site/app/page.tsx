import type { CSSProperties, ReactNode } from "react";
import { AppIcon } from "@/components/AppIcon";
import { Motion } from "@/components/Motion";
import { Shot } from "@/components/Shot";
import { Showcase, type Look } from "@/components/Showcase";
import { site } from "@/lib/site";
import { videos } from "@/lib/videos";

const HERO_SIZES = "(min-width: 1180px) 1100px, 94vw";
/** The windows in the cards are wider than the cards, which cut them off. */
const WIDE_SIZES = "(min-width: 900px) 900px, 130vw";
const HALF_SIZES = "(min-width: 900px) 700px, 130vw";

type Feature = {
  id: string;
  kicker: string;
  title: string;
  body: ReactNode;
  details: ReactNode[];
  shot: string;
  clip: string;
  alt: string;
  /**
   * How the card is laid out: across the page with the window on the right
   * (`wide`) or on the left (`wide-flip`, which shows the window's right
   * side), or half the page with the window below (`half`).
   */
  layout: "wide" | "wide-flip" | "half";
};

const FEATURES: Feature[] = [
  {
    id: "live",
    kicker: "即时渲染",
    title: "点哪里，改哪里",
    body: (
      <>
        没有“进入编辑”这一步：点一下，光标就落在那里，直接打字。正在写的那一段垫着一层柔和的彩虹色，Markdown 标记只在这一段出现，离开就收起。点进去、点出来，文字都留在原处，页面不会跳。
      </>
    ),
    details: [
      "回车另起一段，上一段随即排好",
      <>
        <kbd>⌘</kbd>
        <kbd>/</kbd> 在即时渲染和源码之间切换，光标不动
      </>,
      "列表、任务、链接、公式，都能就地改",
    ],
    shot: "editing",
    clip: "editing",
    alt: "即时渲染：正在编辑的一段垫着彩虹色，显示出它的 Markdown 标记",
    layout: "wide",
  },
  {
    id: "table",
    kicker: "表格",
    title: "表格一格一格地填",
    body: (
      <>
        表格始终是表格。点哪一格就改哪一格，<kbd>Tab</kbd> 到下一格，在最后一格再按一次就新起一行。增删行列、对齐方式，都在表格边上的把手里。
      </>
    ),
    details: [
      <>
        在行首打 <kbd>/</kbd> 插入表格，打拼音首字母也能筛
      </>,
      "离开表格时，源码自动按列对齐",
    ],
    shot: "table",
    clip: "table",
    alt: "表格：点开一格，行把手的菜单里有插入、删除",
    layout: "half",
  },
  {
    id: "picture",
    kicker: "图片",
    title: "图片拿起来就能改",
    body: (
      <>
        从访达拖进来、截图后粘贴都行。点一下选中，拖右下角的圆点改宽度，或者直接定成页面的 25%、50%、75%。
      </>
    ),
    details: ["副本放在文档旁边，原文件挪走也不怕", "可以接 PicGo、uPic 这类上传工具"],
    shot: "picture",
    clip: "picture",
    alt: "图片被选中，四周有框，右下角有改宽度的圆点",
    layout: "half",
  },
  {
    id: "feishu",
    kicker: "飞书",
    title: "一键推送到飞书",
    body: (
      <>
        写好的文档，一键变成一篇排好版的飞书云文档。用你自己的飞书应用、以你本人的身份授权，文档归你所有。同一个文件再推送，改的还是那一篇，只换你改过的段落；飞书上的改动，也可以手动拉回来。
      </>
    ),
    details: ["本机的图片一起传上去，放在原来的位置", "不设置就不联网，也不占启动时间"],
    shot: "feishu",
    clip: "feishu",
    alt: "标题栏的纸飞机按钮，菜单里是推送飞书、拉回改动、飞书设置",
    layout: "wide-flip",
  },
];

/** The looks shown one at a time in a window, in this order. */
const LOOKS: Look[] = [
  {
    id: "wallpaper",
    label: "壁纸",
    shot: "wallpaper",
    seconds: 5,
    alt: "一篇旅行笔记，后面铺着一张照片当壁纸",
    caption: "挑一张图片铺在文档后面，浓淡自己调，字照样清楚。动图和视频也可以。",
  },
  {
    id: "startup",
    label: "开屏",
    shot: "startup",
    clip: "startup",
    seconds: 5.4,
    alt: "开屏动画：一张照片铺满窗口，慢慢放大，几秒后淡出，露出文档",
    caption: "打开应用时，先放几秒你选的图片或视频，再淡出到文档；按任意键就跳过。",
  },
  {
    id: "sky",
    label: "默认星空",
    shot: "sky",
    clip: "sky",
    seconds: 5.4,
    alt: "开屏动画：夜空里的星星亮起，一颗金色的星和 fastText 的名字浮现，然后淡出，露出文档",
    caption: "没选图片时，开屏是一片星空，一颗金色的星和名字从里面浮现。开屏默认关着，在设置里打开。",
  },
];

/** Stars over the hero in the dark theme: left %, top %, size px, and when each twinkles. */
const STARS: [number, number, number, number][] = [
  [6, 44, 1.5, 0.2],
  [12, 18, 2, 2.4],
  [19, 70, 1, 1.1],
  [24, 34, 1.5, 3.6],
  [33, 10, 1, 0.7],
  [38, 56, 1.5, 2.9],
  [47, 22, 1, 1.8],
  [56, 8, 2, 4.2],
  [61, 40, 1, 0.4],
  [68, 64, 1.5, 3.1],
  [74, 26, 1, 1.4],
  [81, 14, 2.5, 2.2],
  [87, 48, 1, 3.8],
  [93, 30, 1.5, 0.9],
  [97, 66, 1, 2.6],
];

/** A custom property for the inline style of an element. */
function vars(values: Record<string, string | number>) {
  return values as CSSProperties;
}

/**
 * Three numbers about speed, measured on a document of 426 KB (18,900
 * lines) by the repository's own performance tests
 * (`what_moving_about_a_long_document_costs` and
 * `what_opening_costs_the_main_thread` in tests/live.rs, release build,
 * Apple Silicon, 2026-12-16). Measure again before changing them.
 */
const SPEED_STATS = [
  { value: "1.2", unit: "ms", label: "打一个字", tone: "--pink" },
  { value: "0.4", unit: "ms", label: "画一帧（120 Hz 的屏幕一帧是 8.3 ms）", tone: "--amber" },
  { value: "15", unit: "ms", label: "打开它，界面停顿的时间", tone: "--green" },
];

/** The smaller things, as cards of words. `icon` is a path on a 24 grid. */
const MORE: { title: string; body: string; icon: string }[] = [
  {
    title: "问一句 AI",
    body: "选中一段，让模型解释、总结、翻译。用你自己的密钥，国内外常用模型和本机的 Ollama 都能接；回答只显示，不改你的文档。",
    icon: "M12 3l1.8 4.9L19 9.7l-4.9 1.8L12 16.5l-1.8-5L5.3 9.7l4.9-1.8zM18.5 14.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z",
  },
  {
    title: "写技术文档也好看",
    body: "代码高亮约 40 种语言，GitHub 提示块、公式、脚注都认得。",
    icon: "M8.5 7L3.5 12l5 5M15.5 7l5 5-5 5M13.5 4.5l-3 15",
  },
  {
    title: "源码和预览并排",
    body: "两边滚动同步，左边打到哪，右边就跟到哪。",
    icon: "M4 5h16v14H4zM12 5v14M7 9h2.5M7 12h2.5M14.5 9h3M14.5 12h3",
  },
  {
    title: "在文件夹里搜索",
    body: "几个文件夹同时开着，一次全搜，完全在本地进行。",
    icon: "M10.5 4a6.5 6.5 0 1 1 0 13 6.5 6.5 0 0 1 0-13zM15.5 15.5L20 20",
  },
  {
    title: "文件还是你的",
    body: "本地的 .md 文件就是文档。没有私有格式，没有数据库，没有账号。",
    icon: "M6.5 3h8l4 4v14h-12zM14.5 3v4h4M9.5 12h5M9.5 16h3.5",
  },
  {
    title: "大纲随手可查",
    body: "侧边栏的大纲点一下就跳过去，亮着的是光标所在的那一节；下级标题多了可以收起来。",
    icon: "M4 6h.01M8 6h12M7 12h.01M11 12h9M7 18h.01M11 18h9",
  },
];

/** The colours the cards' icons take in turn: the icon's streaks and its plate. */
const TONES = ["--pink-ink", "--amber-ink", "--green-ink", "--accent"];

export default function Home() {
  return (
    <>
      <header className="nav">
        <div className="nav-pill">
          <a className="brand" href="#top" aria-label="fastText 首页">
            <AppIcon id="nav" size={30} />
            <span>fastText</span>
          </a>
          <nav className="nav-links" aria-label="页面导航">
            <a href="#features">功能</a>
            <a href="#speed">性能</a>
            <a href="#looks">外观</a>
          </nav>
          <a className="button small" href="#download">
            下载
          </a>
        </div>
      </header>

      <main id="top">
        <section className="hero">
          <div className="hero-bg" aria-hidden="true">
            <div className="aurora" />
            <div className="dots" />
            <div className="hero-sky">
              {STARS.map(([left, top, size, delay], i) => (
                <i
                  key={i}
                  style={vars({ left: `${left}%`, top: `${top}%`, "--size": `${size}px`, "--delay": `${delay}s` })}
                />
              ))}
            </div>
            <div className="flight">
              <i />
              <i />
              <i />
            </div>
          </div>
          <div className="wrap hero-text">
            <AppIcon id="hero" size={88} live className="hero-icon enter" />
            <a className="badge enter" href="#download" style={vars({ "--i": 1 })}>
              <span className="badge-dot" aria-hidden="true" />
              macOS 版{site.version && ` ${site.version}`} 现在可以下载
              <Arrow />
            </a>
            <h1 className="enter" style={vars({ "--i": 2 })}>
              写下去，
              <br />
              就是<span className="ink">排好的样子</span>。
            </h1>
            <p className="lede enter" style={vars({ "--i": 3 })}>
              fastText 把编辑和预览放在同一页：整篇文档按排好的样子显示，点到哪一段，哪一段就地变回 Markdown。用
              Rust 编写，GPU 直接绘制，不套网页。
            </p>
            <div className="actions enter" style={vars({ "--i": 4 })}>
              <a className="button" href={site.downloadUrl}>
                下载 macOS 版
              </a>
              <a className="button ghost" href="#features">
                看看能做什么
                <Arrow />
              </a>
            </div>
            <p className="meta enter" style={vars({ "--i": 5 })}>
              macOS 15 及以上 · Apple 芯片和 Intel 通用
            </p>
          </div>
          <div className="wrap hero-media enter" style={vars({ "--i": 6 })}>
            <div className="glow" aria-hidden="true" />
            <div className="tilt">
              <Shot
                shot="typesetting"
                clip="hero"
                alt="fastText 的窗口：左边是文件夹，右边是一篇排好版的旅行笔记"
                sizes={HERO_SIZES}
                points={1280}
                eager
              />
            </div>
          </div>
        </section>

        <section className="wrap speed" id="speed" aria-labelledby="speed-title">
          <div className="speed-panel" data-reveal>
            <div className="speed-head">
              <Eyebrow>性能</Eyebrow>
              <h2 id="speed-title">快，是第一个功能</h2>
              <p>在一篇 1.9 万行、426 KB 的文档里：</p>
            </div>
            {videos.speed && (
              <div className="speed-media">
                <Shot shot="long" clip="speed" alt="打开一篇三千多行的文档，滚到底再跳到中间" sizes={HALF_SIZES} />
              </div>
            )}
            <dl className="speed-stats">
              {SPEED_STATS.map((stat, i) => (
                <div
                  key={stat.label}
                  className="stat"
                  style={vars({ "--delay": `${0.15 + i * 0.1}s`, "--tone": `var(${stat.tone})` })}
                >
                  <dt>{stat.label}</dt>
                  <dd>
                    {stat.value}
                    <span>{stat.unit}</span>
                  </dd>
                </div>
              ))}
            </dl>
            <p className="speed-note">Apple 芯片的 Mac，release 构建，由仓库里的性能测试在无头窗口中测得。</p>
          </div>
        </section>

        <section className="wrap section" id="features" aria-labelledby="features-title">
          <SectionHead id="features-title" eyebrow="功能" title="所见即所写">
            没有左右两栏来回对照，排好的文档本身就能编辑。
          </SectionHead>
          <div className="bento">
            {FEATURES.map((feature) => (
              <FeatureCard key={feature.id} feature={feature} />
            ))}
          </div>
        </section>

        <section className="wrap section" id="looks" aria-labelledby="looks-title">
          <SectionHead id="looks-title" eyebrow="外观" title="换成你喜欢的样子">
            浅色、深色跟着系统走；壁纸、开屏、字体、行距，还有正在写的那一段的样子，都能换。
          </SectionHead>
          <div data-reveal>
            <Showcase looks={LOOKS} sizes={HERO_SIZES} />
          </div>
        </section>

        <section className="wrap section" aria-labelledby="more-title">
          <SectionHead id="more-title" eyebrow="细节" title="还有这些" />
          <div className="more-grid">
            {MORE.map((item, i) => (
              <article
                key={item.title}
                className="card more"
                data-reveal
                data-spot
                style={vars({ "--delay": `${(i % 3) * 0.08}s` })}
              >
                <span className="more-icon" style={vars({ "--tone": `var(${TONES[i % TONES.length]})` })}>
                  <svg viewBox="0 0 24 24" aria-hidden="true">
                    <path d={item.icon} />
                  </svg>
                </span>
                <h3>{item.title}</h3>
                <p>{item.body}</p>
              </article>
            ))}
          </div>
        </section>

        <section className="wrap section download" id="download" aria-labelledby="download-title">
          <div className="download-panel" data-reveal>
            <div className="aurora" aria-hidden="true" />
            <AppIcon id="download" size={96} className="download-icon" />
            <h2 id="download-title">下载 fastText</h2>
            <p>macOS 15 及以上，Apple 芯片和 Intel 都能用。</p>
            <a className="button light" href={site.downloadUrl}>
              下载 macOS 版
            </a>
            {site.version && <p className="download-version">版本 {site.version}</p>}
          </div>
          <div className="notes">
            <div className="card" data-reveal>
              <h3>第一次打开</h3>
              <p>
                fastText 还没有经过 Apple 公证，从网上下载后第一次打开会被系统拦下。打开“系统设置 →
                隐私与安全性”，在下面找到 fastText，点“仍要打开”。之后就和别的应用一样了。
              </p>
            </div>
            <div className="card" data-reveal style={vars({ "--delay": "0.08s" })}>
              <h3>Windows</h3>
              <p>Windows 版还在测试，准备好了会放在这里。</p>
            </div>
          </div>
        </section>
      </main>

      <Motion />

      <footer className="wrap footer">
        <a className="brand" href="#top">
          <AppIcon id="footer" size={24} />
          <span>fastText</span>
        </a>
        <span>用 Rust 写的 Markdown 编辑器 · © 2026</span>
      </footer>
    </>
  );
}

/** The head of a section: a label, a title, and a line under it. */
function SectionHead({
  id,
  eyebrow,
  title,
  children,
}: {
  id: string;
  eyebrow: string;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className="section-head" data-reveal>
      <Eyebrow>{eyebrow}</Eyebrow>
      <h2 id={id}>{title}</h2>
      {children && <p>{children}</p>}
    </div>
  );
}

/** A feature: words, and a window of the app that runs off the card's edge. */
function FeatureCard({ feature }: { feature: Feature }) {
  const half = feature.layout === "half";
  return (
    <article id={feature.id} className={`card feature ${feature.layout}`} data-reveal data-spot>
      <div className="feature-text">
        <p className="kicker">
          <Streak /> {feature.kicker}
        </p>
        <h3>{feature.title}</h3>
        <p className="body">{feature.body}</p>
        <ul className="details">
          {feature.details.map((detail, i) => (
            <li key={i} style={vars({ "--n": i })}>
              {detail}
            </li>
          ))}
        </ul>
      </div>
      <div className="feature-media">
        <Shot shot={feature.shot} clip={feature.clip} alt={feature.alt} sizes={half ? HALF_SIZES : WIDE_SIZES} />
      </div>
    </article>
  );
}

/** A small label in a pill, with the icon's streaks before it. */
function Eyebrow({ children }: { children: ReactNode }) {
  return (
    <p className="eyebrow">
      <Streak /> {children}
    </p>
  );
}

/** The three streaks of the app's icon, as a small mark before a label. */
function Streak() {
  return (
    <svg className="streak" viewBox="0 0 22 12" aria-hidden="true">
      <rect x="0" y="0" width="22" height="2.4" rx="1.2" fill="var(--pink)" />
      <rect x="5" y="4.8" width="17" height="2.4" rx="1.2" fill="var(--amber)" />
      <rect x="9" y="9.6" width="13" height="2.4" rx="1.2" fill="var(--green)" />
    </svg>
  );
}

function Arrow() {
  return (
    <svg className="arrow" viewBox="0 0 16 16" aria-hidden="true">
      <path d="M3 8h9.5M8.5 4l4 4-4 4" />
    </svg>
  );
}
