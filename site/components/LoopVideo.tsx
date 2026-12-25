"use client";

import { useEffect, useRef, useState } from "react";

/**
 * A silent clip that plays in a loop while it is on screen and pauses when
 * it is not. Nothing is downloaded until it first comes into view, and it
 * stays on its poster for visitors who asked for less motion.
 *
 * With `playing` given, whoever shows it also decides when it plays (the
 * looks take turns in one window): it starts over from the beginning each
 * time `playing` turns true, and is fetched ahead as soon as it is on
 * screen, so that it is ready by then.
 */
export function LoopVideo({
  src,
  poster,
  label,
  className,
  playing,
}: {
  src: string;
  poster: string;
  label: string;
  className?: string;
  playing?: boolean;
}) {
  const ref = useRef<HTMLVideoElement>(null);
  const [visible, setVisible] = useState(false);
  const wasPlaying = useRef(false);

  useEffect(() => {
    const video = ref.current;
    if (!video) return;
    // A clip hidden for the other theme is never seen, so never loaded.
    const observer = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting), {
      threshold: 0.3,
    });
    observer.observe(video);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const video = ref.current;
    if (!video) return;
    if (visible && playing !== undefined) video.preload = "auto";
    const lessMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const play = visible && playing !== false && !lessMotion;
    if (play) {
      if (playing && !wasPlaying.current) video.currentTime = 0;
      video.play().catch(() => {});
    } else {
      video.pause();
    }
    wasPlaying.current = play;
  }, [visible, playing]);

  return (
    <video
      ref={ref}
      className={className}
      poster={poster}
      aria-label={label}
      width={1280}
      height={800}
      muted
      loop
      playsInline
      preload="none"
    >
      <source src={src} type="video/mp4" />
    </video>
  );
}
