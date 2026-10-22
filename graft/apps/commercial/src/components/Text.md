# apps/commercial/src/components/Text.tsx

- RevealProps · type · L5-L10 — type RevealProps = { start: number; duration?: number; children: ReactNode; style?: CSSProperties; };
- Reveal · function · L12-L37 — Reveal: React.FC<RevealProps> = ({ start, duration = 18, children, style, })
- FadeProps · type · L39-L46 — type FadeProps = { start: number; duration?: number; out?: number; outDuration?: number; children: ReactNode; style?: CSSProperties; };
- Fade · function · L48-L71 — Fade: React.FC<FadeProps> = ({ start, duration = 14, out, outDuration = 14, children, style, })
