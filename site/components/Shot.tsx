import { LoopVideo } from "./LoopVideo";
import { videos, type Theme } from "@/lib/videos";

/**
 * A window of the app: a recorded clip when there is one, otherwise a
 * screenshot, each in the visitor's theme. The screenshots are made by
 * `scripts/make-shots.sh` as `public/shots/<name>-<theme>-<1x|2x>.webp`;
 * `points` is the width of the window they show, as that script sizes it.
 * `playing`, where given, decides when the clip plays (see LoopVideo).
 */
export function Shot({
  shot,
  clip,
  alt,
  sizes,
  points = 1024,
  eager = false,
  playing,
}: {
  shot: string;
  clip?: string;
  alt: string;
  sizes: string;
  points?: number;
  eager?: boolean;
  playing?: boolean;
}) {
  const themes = clip ? videos[clip] : undefined;
  const height = (points * 10) / 16;
  return (
    <figure className="window" style={{ "--points": points } as React.CSSProperties}>
      <span className="lights" aria-hidden="true">
        <i />
        <i />
        <i />
      </span>
      {themes && themes.length > 0 ? (
        themes.length === 1 ? (
          <Clip name={clip!} theme={themes[0]} label={alt} playing={playing} />
        ) : (
          <>
            <Clip name={clip!} theme="light" label={alt} className="only-light" playing={playing} />
            <Clip name={clip!} theme="dark" label={alt} className="only-dark" playing={playing} />
          </>
        )
      ) : (
        <picture>
          <source
            media="(prefers-color-scheme: dark)"
            srcSet={srcSet(shot, "dark", points)}
            sizes={sizes}
          />
          <img
            src={`/shots/${shot}-light-1x.webp`}
            srcSet={srcSet(shot, "light", points)}
            sizes={sizes}
            width={points}
            height={height}
            alt={alt}
            loading={eager ? "eager" : "lazy"}
            fetchPriority={eager ? "high" : undefined}
            decoding="async"
          />
        </picture>
      )}
    </figure>
  );
}

function srcSet(shot: string, theme: Theme, points: number) {
  return `/shots/${shot}-${theme}-1x.webp ${points}w, /shots/${shot}-${theme}-2x.webp ${points * 2}w`;
}

function Clip({
  name,
  theme,
  label,
  className,
  playing,
}: {
  name: string;
  theme: Theme;
  label: string;
  className?: string;
  playing?: boolean;
}) {
  return (
    <LoopVideo
      src={`/videos/${name}-${theme}.mp4`}
      poster={`/videos/${name}-${theme}.webp`}
      label={label}
      className={className}
      playing={playing}
    />
  );
}
