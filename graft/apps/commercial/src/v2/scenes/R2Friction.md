# apps/commercial/src/v2/scenes/R2Friction.tsx

- Block · type · L8-L14 — type Block = { lane: 0 | 1 | 2; y: number; h: number; title: string; lines: string[]; };
- hash01 · function · L37-L37 — hash01 = (k: number): number
- R2Friction · function · L39-L149 — R2Friction: React.FC = ()
- jitter · function · L45-L48 — jitter = (period: number, amp: number, seed: number): number
- laneX · function · L50-L55 — laneX = (lane: 0 | 1 | 2): number
- renderBlock · function · L57-L99 — renderBlock = (b: Block, seed: number)
