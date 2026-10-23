# apps/commercial/src/v3/ui.tsx

- Kicker · function · L5-L27 — Kicker: React.FC<{ children: React.ReactNode; tone?: "muted" | "green"; left?: number; top: number; }> = ({ children, tone = "muted", left = MARGIN, top })
- Headline · function · L29-L55 — Headline: React.FC<{ lines: string[]; size?: number; left?: number; top: number; dy?: number; opacity?: number; }> = ({ lines, size = 88, left = MARGIN, top, dy = 0, opacity = 1 })
- Rule · function · L57-L76 — Rule: React.FC<{ top: number; left?: number; width: number; height?: number; color?: string; opacity?: number; }> = ({ top, left = MARGIN, width, height = 1, color = palette.border, opacity = 1 })
- StatusChip · function · L78-L123 — StatusChip: React.FC<{ label: string; tone: "run" | "fail" | "retry" | "done"; left?: number; top: number; opacity?: number; }> = ({ label, tone, left, top, opacity = 1 })
- ProductWindow · function · L130-L182 — ProductWindow: React.FC<{ src: string; region: { x: number; y: number; w: number; h: number }; win: { x: number; y: number; w: number }; push?: number; dx?: number; dy?: number; opacity?: number; }> = ({ src, region, win, push = 1, dx = 0, dy = 0, opacity = 1 })
