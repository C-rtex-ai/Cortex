import type { ReactNode } from "react";

import type { MenuAction } from "../agentActions";

/** One icon per action. Start is a power symbol and Resume a play triangle, since both can be on screen at once. */
const PATHS: Record<MenuAction, ReactNode> = {
  pause: (
    <>
      <path d="M5.5 3.5v9" />
      <path d="M10.5 3.5v9" />
    </>
  ),
  resume: <path d="M5 3.5v9l7-4.5z" />,
  stop: <rect x="4" y="4" width="8" height="8" rx="1" />,
  start: (
    <>
      <path d="M8 2.5v5" />
      <path d="M4.9 4.6a5 5 0 1 0 6.2 0" />
    </>
  ),
  edit: (
    <>
      <path d="M10.5 3.2l2.3 2.3" />
      <path d="M3 13l.6-2.6 7-7 2.3 2.3-7 7z" />
    </>
  ),
  restart: (
    <>
      <path d="M12.8 8a4.8 4.8 0 1 1-1.5-3.5" />
      <path d="M12.6 2.6v2.7h-2.7" />
    </>
  ),
  remove: (
    <>
      <path d="M3 4.5h10" />
      <path d="M6.5 4.5V3h3v1.5" />
      <path d="M4.5 4.5l.6 8h5.8l.6-8" />
    </>
  ),
};

/** Decorative: the row's text says what it does. */
export function MenuIcon({ action }: { action: MenuAction }) {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {PATHS[action]}
    </svg>
  );
}
