"use client";

import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Shot } from "./Shot";

export type Look = {
  id: string;
  label: string;
  shot: string;
  /** A clip of it, in lib/videos.ts, played each time it is picked. */
  clip?: string;
  /** How long it is shown before the next, in seconds. */
  seconds: number;
  alt: string;
  caption: string;
};

/**
 * A few looks of the app in one window, with tabs to pick one. While it is
 * on screen and nobody has picked, it moves on to the next look by itself:
 * the bar under the tab shows when, and its animation ending is what moves
 * it on. Picking a look stops that, and so does asking for less motion.
 */
export function Showcase({ looks, sizes }: { looks: Look[]; sizes: string }) {
  const [current, setCurrent] = useState(0);
  const [auto, setAuto] = useState(false);
  const [visible, setVisible] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const tabs = useRef<(HTMLButtonElement | null)[]>([]);

  useEffect(() => {
    const element = ref.current;
    if (!element || !("IntersectionObserver" in window)) return;
    if (!window.matchMedia("(prefers-reduced-motion: reduce)").matches) setAuto(true);
    const observer = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting), {
      threshold: 0.45,
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const pick = (index: number) => {
    setCurrent(index);
    setAuto(false);
  };

  // Arrow keys move between the tabs, as in a tab list.
  const onKeyDown = (event: KeyboardEvent) => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const next = (current + step + looks.length) % looks.length;
    pick(next);
    tabs.current[next]?.focus();
  };

  return (
    <div
      ref={ref}
      className="showcase"
      data-auto={auto ? "" : undefined}
      data-visible={visible ? "" : undefined}
    >
      <div className="look-tabs" role="tablist" aria-label="外观" onKeyDown={onKeyDown}>
        {looks.map((look, i) => (
          <button
            key={look.id}
            ref={(tab) => {
              tabs.current[i] = tab;
            }}
            type="button"
            role="tab"
            id={`look-tab-${look.id}`}
            aria-selected={i === current}
            aria-controls={`look-${look.id}`}
            tabIndex={i === current ? 0 : -1}
            onClick={() => pick(i)}
          >
            {look.label}
            <span
              className="look-progress"
              aria-hidden="true"
              style={{ animationDuration: `${look.seconds}s` }}
              onAnimationEnd={() => setCurrent((i + 1) % looks.length)}
            />
          </button>
        ))}
      </div>
      <div className="look-stage">
        <div className="glow" aria-hidden="true" />
        {looks.map((look, i) => (
          <div
            key={look.id}
            id={`look-${look.id}`}
            className="look"
            role="tabpanel"
            aria-labelledby={`look-tab-${look.id}`}
            data-current={i === current ? "" : undefined}
            inert={i !== current}
          >
            <Shot
              shot={look.shot}
              clip={look.clip}
              playing={i === current}
              alt={look.alt}
              sizes={sizes}
              points={1280}
            />
          </div>
        ))}
      </div>
      <p className="look-caption" aria-live="polite">
        {looks[current].caption}
      </p>
    </div>
  );
}
