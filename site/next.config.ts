import type { NextConfig } from "next";

// A static site: `next build` writes plain HTML, CSS and files into `out/`,
// which Cloudflare Pages (or any static host) serves as they are.
const config: NextConfig = {
  output: "export",
  images: { unoptimized: true },
  poweredByHeader: false,
  // `next dev` would otherwise write an AGENTS.md of its own into this
  // folder; the repository's AGENTS.md at the root is the one to follow.
  agentRules: false,
  experimental: { agentUpgrade: false },
};

export default config;
