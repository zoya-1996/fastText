import { readFileSync } from "node:fs";
import { join } from "node:path";

/** The version of the app, read from the repository's Cargo.toml at build time. */
function appVersion(): string {
  try {
    const cargo = readFileSync(join(process.cwd(), "..", "Cargo.toml"), "utf8");
    return cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1] ?? "";
  } catch {
    return "";
  }
}

export const site = {
  name: "fastText",
  version: appVersion(),
  /**
   * Where the download buttons go: the newest published release on GitHub.
   * It only opens for visitors while the repository is public.
   */
  downloadUrl: "https://github.com/zoya-1996/fastText/releases/latest",
  title: "fastText · 用 Rust 写的 Markdown 编辑器",
  description:
    "写下去，就是排好的样子。fastText 是一个用 Rust 编写、由 GPU 绘制的 Markdown 编辑器：即时渲染、表格一格一格地填、一键推送到飞书。",
};
