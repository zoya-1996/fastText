/**
 * The app's icon, "疾光 · 光标", drawn from the same shapes as
 * `scripts/make-icon.swift` (on its 1024 grid, with y turned to run down),
 * so that its parts can move: the streaks fly in, the caret blinks and the
 * star twinkles. `id` keeps the gradients of two icons on a page apart.
 */
export function AppIcon({
  id,
  size,
  live = false,
  className,
}: {
  id: string;
  size: number;
  /** Animate the parts, as in the hero. */
  live?: boolean;
  className?: string;
}) {
  const streaks = [
    { x: 250, y: 392, width: 300, color: "#F472B6" },
    { x: 190, y: 490, width: 360, color: "#FBBF24" },
    { x: 290, y: 588, width: 260, color: "#34D399" },
  ];
  return (
    <svg
      className={`app-icon${live ? " live" : ""}${className ? ` ${className}` : ""}`}
      width={size}
      height={size}
      viewBox="0 0 1024 1024"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={`${id}-plate`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#3B3A8F" />
          <stop offset="1" stopColor="#17163D" />
        </linearGradient>
        {streaks.map((streak, i) => (
          <linearGradient key={i} id={`${id}-streak-${i}`} x1="0" y1="0" x2="1" y2="0">
            <stop offset="0" stopColor={streak.color} stopOpacity="0" />
            <stop offset="1" stopColor={streak.color} />
          </linearGradient>
        ))}
      </defs>
      <rect x="100" y="100" width="824" height="824" rx="185" fill={`url(#${id}-plate)`} />
      <g className="icon-streaks">
        {streaks.map((streak, i) => (
          <rect
            key={i}
            className="icon-streak"
            x={streak.x}
            y={streak.y}
            width={streak.width}
            height="44"
            rx="22"
            fill={`url(#${id}-streak-${i})`}
          />
        ))}
      </g>
      <g className="icon-caret" fill="#FFFFFF">
        <rect x="596" y="300" width="64" height="424" rx="32" />
        <rect x="532" y="284" width="192" height="52" rx="26" />
        <rect x="532" y="688" width="192" height="52" rx="26" />
      </g>
      <path
        className="icon-star"
        fill="#FDE68A"
        d="M800 210C807 251 821 265 862 272C821 279 807 293 800 334C793 293 779 279 738 272C779 265 793 251 800 210Z"
      />
    </svg>
  );
}
