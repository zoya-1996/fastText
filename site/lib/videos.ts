export type Theme = "light" | "dark";

/**
 * The clips, by name, and the themes each was made in.
 *
 * A clip named `hero` made in the light theme is two files:
 * `public/videos/hero-light.mp4` and a picture from it,
 * `public/videos/hero-light.webp`, shown until it plays. A clip with no
 * entry here shows its screenshot instead; one made in a single theme
 * plays in both.
 *
 * `startup` and `sky` (the startup animation with a picture, and as it
 * comes) are made by scripts/make-shots.sh from frames the app draws. The
 * others are to be recorded: hero, editing, table, picture, feishu, and
 * speed, which has no screenshot: the panel about speed shows it once it
 * is listed here.
 */
export const videos: Record<string, Theme[]> = {
  startup: ["light", "dark"],
  sky: ["light", "dark"],
};
