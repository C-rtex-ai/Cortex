# apps/commercial/src/v3/wiring.tsx

- InstructionStrip · function · L25-L126 — InstructionStrip: React.FC<{ label: string; tone: "muted" | "live" | "done"; armed: number; y: number; opacity: number; }> = ({ label, tone, armed, y, opacity })
- Wiring · function · L132-L181 — Wiring: React.FC<{ thread: number; rail: number; drops: [number, number, number]; opacity?: number; }> = ({ thread, rail, drops, opacity = 1 })
- LaneColumn · function · L184-L256 — LaneColumn: React.FC<{ index: number; headerOpacity: number; headerDy: number; status: { label: string; tone: "run" | "fail" | "retry" | "done" } | null; logCount: number; logOpacity: number; }> = ({ index, headerOpacity, headerDy, status, logCount, logOpacity })
