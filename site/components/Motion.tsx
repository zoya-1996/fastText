"use client";

import { useEffect } from "react";

/**
 * Lets the parts of the page marked `data-reveal` rise into place as they
 * scroll into view. Nothing is hidden until this has run, so the page reads
 * the same without scripts, and nothing moves for visitors who asked for
 * less motion. Parts already on screen when it runs are left as they are,
 * so that nothing blinks out and back in.
 *
 * It also tells the cards marked `data-spot` where the pointer is over them
 * (`--mx`, `--my`), for the light that follows it.
 */
export function Motion() {
  useEffect(() => {
    const follow = (event: PointerEvent) => {
      const card = (event.target as Element | null)?.closest?.<HTMLElement>("[data-spot]");
      if (!card) return;
      const box = card.getBoundingClientRect();
      card.style.setProperty("--mx", `${event.clientX - box.left}px`);
      card.style.setProperty("--my", `${event.clientY - box.top}px`);
    };
    document.addEventListener("pointermove", follow, { passive: true });
    const stopFollowing = () => document.removeEventListener("pointermove", follow);

    if (
      window.matchMedia("(prefers-reduced-motion: reduce)").matches ||
      !("IntersectionObserver" in window)
    ) {
      return stopFollowing;
    }
    const parts = Array.from(document.querySelectorAll<HTMLElement>("[data-reveal]"));
    const height = window.innerHeight;
    for (const part of parts) {
      const box = part.getBoundingClientRect();
      if (box.top < height && box.bottom > 0) part.dataset.shown = "";
    }
    document.documentElement.dataset.motion = "";
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          (entry.target as HTMLElement).dataset.shown = "";
          observer.unobserve(entry.target);
        }
      },
      { rootMargin: "0px 0px -8% 0px", threshold: 0.12 },
    );
    for (const part of parts) {
      if (!("shown" in part.dataset)) observer.observe(part);
    }
    return () => {
      observer.disconnect();
      stopFollowing();
    };
  }, []);

  return null;
}
