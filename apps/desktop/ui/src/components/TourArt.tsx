import { useId, type CSSProperties } from "react";

import logoUrl from "../assets/logo.png";
import type { StepState } from "../onboarding/model";
import type { TourArtId } from "../onboarding/tour";
import styles from "./TourArt.module.css";

/*
 * The picture of each tour screen, drawn here in SVG so it needs no file and takes the window's tokens. They are
 * decoration: the words next to them carry everything a person needs, so nothing here is read out. What they show of
 * the person's setup (a CLI that is ready, an agent that exists) is only what Cortex has observed.
 *
 * A transform in CSS replaces the `transform` attribute, so an element that moves has a plain `<g transform>` around it.
 */

export interface ArtRuntime {
  name: string;
  ready: boolean;
}

interface ArtProps {
  id: TourArtId;
  /** What Cortex has seen of the step this picture belongs to; `null` for the others. */
  state: StepState | null;
  /** The three steps in order, for the closing picture. */
  steps: StepState[];
  /** The CLIs the Core lists, for the opening picture. */
  runtimes: ArtRuntime[];
}

const CX = 320;
const CY = 260;

const delay = (seconds: number) => ({ "--d": `${seconds}s` }) as CSSProperties;

function Defs({ p }: { p: string }) {
  return (
    <defs>
      <linearGradient id={`${p}-forest`} x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" className={styles.stopHi} />
        <stop offset="1" className={styles.stopLo} />
      </linearGradient>
      <linearGradient id={`${p}-panel`} x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" className={styles.stopPanelHi} />
        <stop offset="1" className={styles.stopPanelLo} />
      </linearGradient>
      <radialGradient id={`${p}-halo`}>
        <stop offset="0" className={styles.stopHalo} stopOpacity="0.6" />
        <stop offset="1" className={styles.stopHalo} stopOpacity="0" />
      </radialGradient>
      <filter id={`${p}-shadow`} x="-30%" y="-30%" width="160%" height="175%">
        <feDropShadow dx="0" dy="18" stdDeviation="16" floodOpacity="0.55" className={styles.shadow} />
      </filter>
    </defs>
  );
}

function Check({ className = styles.onGreen }: { className?: string }) {
  return <path d="M-7 0.5l5 5.5 9-11" className={className} strokeWidth={3} />;
}

function Welcome({ p, runtimes }: { p: string; runtimes: ArtRuntime[] }) {
  const slots = Array.from({ length: 5 }, (_, index) => {
    const angle = ((-90 + index * 72) * Math.PI) / 180;
    const cos = Math.cos(angle);
    const sin = Math.sin(angle);
    return { x: CX + cos * 170, y: CY + sin * 170, cos, sin, runtime: runtimes[index] };
  });
  return (
    <g>
      <circle cx={CX} cy={CY} r={250} fill={`url(#${p}-halo)`} />
      <g className={styles.spin}>
        <circle cx={CX} cy={CY} r={214} className={styles.line} strokeDasharray="1 9" strokeLinecap="round" />
        <circle cx={CX} cy={CY} r={252} className={styles.lineSoft} strokeDasharray="70 46" opacity={0.7} />
        <circle cx={CX + 252} cy={CY} r={6} className={styles.leaf} />
        <circle cx={CX - 126} cy={CY + 218} r={4.5} className={styles.leaf} opacity={0.7} />
        <circle cx={CX - 100} cy={CY - 231} r={3.5} className={styles.faint} />
      </g>
      <g className={styles.float}>
        {slots.map((slot, index) => (
          <line
            key={`link-${index}`}
            x1={CX}
            y1={CY}
            x2={slot.x}
            y2={slot.y}
            className={slot.runtime?.ready ? `${styles.lineLeaf} ${styles.flow}` : styles.line}
            strokeDasharray={slot.runtime?.ready ? undefined : "2 8"}
          />
        ))}
        <circle cx={CX} cy={CY} r={84} className={`${styles.lineSoft} ${styles.pulse}`} />
        <circle cx={CX} cy={CY} r={84} className={`${styles.lineSoft} ${styles.pulse}`} style={delay(1.4)} />
        {slots.map((slot, index) => (
          <g key={`node-${index}`} transform={`translate(${slot.x} ${slot.y})`}>
            <g className={styles.pop} style={delay(0.35 + index * 0.09)}>
              {slot.runtime ? (
                <>
                  <circle r={31} fill={slot.runtime.ready ? `url(#${p}-forest)` : `url(#${p}-panel)`} className={slot.runtime.ready ? undefined : styles.stroked} filter={`url(#${p}-shadow)`} />
                  {slot.runtime.ready ? <Check /> : <circle r={5} className={styles.faint} />}
                </>
              ) : (
                <circle r={26} className={styles.slot} />
              )}
              {slot.runtime ? (
                <text
                  x={slot.cos * 50}
                  y={slot.sin * 50 + 4}
                  textAnchor={slot.cos > 0.3 ? "start" : slot.cos < -0.3 ? "end" : "middle"}
                  className={styles.label}
                >
                  {slot.runtime.name.length > 16 ? `${slot.runtime.name.slice(0, 15)}…` : slot.runtime.name}
                </text>
              ) : null}
            </g>
          </g>
        ))}
        <g filter={`url(#${p}-shadow)`}>
          <rect x={CX - 64} y={CY - 64} width={128} height={128} rx={36} fill={`url(#${p}-panel)`} className={styles.stroked} />
          <rect x={CX - 63} y={CY - 63} width={126} height={126} rx={35} fill="none" className={styles.lineSoft} opacity={0.5} />
        </g>
        <image href={logoUrl} x={CX - 36} y={CY - 36} width={72} height={72} />
      </g>
      <circle cx={92} cy={118} r={4} className={`${styles.leaf} ${styles.floatAlt}`} />
      <circle cx={556} cy={404} r={5} className={`${styles.faint} ${styles.float}`} />
      <circle cx={522} cy={96} r={3} className={`${styles.leaf} ${styles.floatSlow}`} opacity={0.7} />
    </g>
  );
}

function Cli({ p, state }: { p: string; state: StepState | null }) {
  const tone = state === "done" ? "ok" : state === "checking" ? "wait" : "todo";
  const label = tone === "ok" ? "Ready" : tone === "wait" ? "Checking" : "Needs setup";
  const rows = [
    { y: 262, w: 236 },
    { y: 284, w: 188 },
    { y: 306, w: 262 },
    { y: 328, w: 126 },
  ];
  return (
    <g>
      <circle cx={CX} cy={CY} r={250} fill={`url(#${p}-halo)`} />
      <g className={styles.float}>
        <g transform={`rotate(4 ${CX + 20} ${CY})`}>
          <rect x={150} y={128} width={400} height={252} rx={20} fill={`url(#${p}-panel)`} className={styles.stroked} opacity={0.5} />
        </g>
        <g filter={`url(#${p}-shadow)`}>
          <rect x={110} y={142} width={410} height={252} rx={20} fill={`url(#${p}-panel)`} className={styles.stroked} />
        </g>
        <path d="M110 190H520" className={styles.line} />
        {[0, 1, 2].map((dot) => (
          <circle key={dot} cx={140 + dot * 20} cy={166} r={5.5} className={dot === 0 ? styles.leaf : styles.faint} opacity={dot === 0 ? 0.9 : 0.8} />
        ))}
        <path d="M142 226l13 9-13 9" className={`${styles.leafStroke} ${styles.draw}`} pathLength={1} strokeDasharray={1} style={delay(0.35)} />
        <rect x={170} y={228} width={152} height={14} rx={7} className={styles.barStrong} />
        <rect x={330} y={226} width={9} height={18} rx={2} className={`${styles.leaf} ${styles.blink}`} />
        {rows.map((row, index) => (
          <g key={row.y} className={styles.pop} style={delay(0.45 + index * 0.1)}>
            <rect x={142} y={row.y} width={row.w} height={10} rx={5} className={styles.bar} />
          </g>
        ))}
        <g transform="translate(372 340)">
          <g className={styles.pop} style={delay(0.75)}>
            <rect width={168} height={48} rx={24} fill={tone === "ok" ? `url(#${p}-forest)` : `url(#${p}-panel)`} className={tone === "ok" ? undefined : styles.stroked} filter={`url(#${p}-shadow)`} />
            {tone === "ok" ? (
              <>
                <circle cx={26} cy={24} r={12} className={styles.onGreenFill} opacity={0.18} />
                <g transform="translate(26 24)">
                  <Check />
                </g>
              </>
            ) : tone === "wait" ? (
              <>
                <circle cx={18} cy={24} r={3.5} className={`${styles.faint} ${styles.dotA}`} />
                <circle cx={29} cy={24} r={3.5} className={`${styles.faint} ${styles.dotB}`} />
                <circle cx={40} cy={24} r={3.5} className={`${styles.faint} ${styles.dotC}`} />
              </>
            ) : (
              <>
                <circle cx={26} cy={24} r={11} fill="none" className={styles.stroked} />
                <path d="M21 24h10" className={styles.iconStroke} />
              </>
            )}
            <text x={tone === "wait" ? 56 : 50} y={29} className={tone === "ok" ? styles.labelOnGreen : styles.labelStrong}>
              {label}
            </text>
          </g>
        </g>
        <g transform="translate(86 122)">
          <g className={`${styles.pop} ${styles.floatAlt}`} style={delay(0.6)}>
            <circle r={34} fill={`url(#${p}-panel)`} className={styles.stroked} filter={`url(#${p}-shadow)`} />
            <path d="M0 -14l12 7v14l-12 7-12-7v-14zM-12 -7l12 7 12-7M0 0v14" className={styles.iconStroke} />
          </g>
        </g>
        <g transform="translate(568 168)">
          <g className={`${styles.pop} ${styles.floatSlow}`} style={delay(0.7)}>
            <circle r={30} fill={`url(#${p}-panel)`} className={styles.stroked} filter={`url(#${p}-shadow)`} />
            <circle cx={-6} cy={0} r={7} fill="none" className={styles.iconStroke} />
            <path d="M1 0h15M12 0v6M17 0v4" className={styles.iconStroke} />
          </g>
        </g>
      </g>
    </g>
  );
}

function AgentCard({ p, rotate, opacity }: { p: string; rotate: number; opacity: number }) {
  return (
    <g transform={`rotate(${rotate} ${CX} ${CY + 10})`}>
      <rect x={160} y={146} width={320} height={226} rx={22} fill={`url(#${p}-panel)`} className={styles.stroked} opacity={opacity} />
    </g>
  );
}

function Agent({ p, state }: { p: string; state: StepState | null }) {
  const made = state === "done";
  return (
    <g>
      <circle cx={CX} cy={CY} r={250} fill={`url(#${p}-halo)`} />
      <g className={styles.float}>
        <AgentCard p={p} rotate={-7} opacity={0.45} />
        <AgentCard p={p} rotate={5} opacity={0.75} />
        <g filter={`url(#${p}-shadow)`}>
          <rect x={160} y={140} width={320} height={232} rx={22} fill={`url(#${p}-panel)`} className={styles.stroked} />
        </g>
        <g className={styles.pop} style={delay(0.2)}>
          <rect x={186} y={166} width={48} height={48} rx={14} fill={`url(#${p}-forest)`} />
          <g transform="translate(210 190)">
            <circle r={6} fill="none" className={styles.onGreen} strokeWidth={2} />
            {Array.from({ length: 5 }, (_, index) => {
              const angle = ((-90 + index * 72) * Math.PI) / 180;
              return <circle key={index} cx={Math.cos(angle) * 14} cy={Math.sin(angle) * 14} r={3} className={styles.onGreenFill} />;
            })}
          </g>
        </g>
        <rect x={248} y={172} width={118} height={13} rx={6.5} className={styles.ink} opacity={0.88} />
        <rect x={248} y={194} width={72} height={9} rx={4.5} className={styles.bar} />
        <g transform="translate(380 168)">
          <rect width={80} height={26} rx={13} className={made ? styles.moss : styles.slot} />
          <circle cx={15} cy={13} r={4.5} className={made ? `${styles.leaf} ${styles.breathe}` : styles.faint} />
          <rect x={27} y={9} width={40} height={8} rx={4} className={styles.barStrong} />
        </g>
        <path d="M186 232H454" className={styles.line} />
        {[252, 276, 300].map((y, index) => (
          <g key={y} className={styles.pop} style={delay(0.4 + index * 0.1)}>
            <rect x={186} y={y} width={34} height={9} rx={4.5} className={styles.faint} opacity={0.5} />
            <rect x={232} y={y} width={[196, 150, 172][index]} height={9} rx={4.5} className={styles.bar} />
          </g>
        ))}
        <g transform="translate(186 328)">
          <rect width={128} height={28} rx={14} className={styles.bar} />
          <path d="M14 9h5l2 2.5h8a1.5 1.5 0 0 1 1.5 1.5v7a1.5 1.5 0 0 1-1.5 1.5H14a1.5 1.5 0 0 1-1.5-1.5V10.5A1.5 1.5 0 0 1 14 9z" fill="none" className={styles.iconStroke} strokeWidth={1.6} />
          <rect x={44} y={10} width={64} height={8} rx={4} className={styles.barStrong} />
        </g>
        <g transform="translate(494 140)">
          {made ? null : (
            <>
              <circle r={27} className={`${styles.lineLeaf} ${styles.pulse}`} />
              <circle r={27} className={`${styles.lineLeaf} ${styles.pulse}`} style={delay(1.4)} />
            </>
          )}
          <g className={styles.pop} style={delay(0.55)}>
            <circle r={27} fill={`url(#${p}-forest)`} filter={`url(#${p}-shadow)`} />
            <path d="M-9 0H9M0 -9V9" className={styles.onGreen} />
          </g>
        </g>
      </g>
    </g>
  );
}

function Start({ p, state }: { p: string; state: StepState | null }) {
  const running = state === "done";
  return (
    <g>
      <circle cx={CX} cy={CY} r={250} fill={`url(#${p}-halo)`} />
      <g className={styles.float}>
        <path d="M296 256H326" className={`${styles.lineLeaf} ${styles.flow}`} />
        <path d="M416 234C436 214 428 176 446 166" className={`${styles.lineLeaf} ${styles.flow}`} />
        <path d="M416 278C436 298 428 332 446 340" className={`${styles.lineLeaf} ${styles.flow}`} />
        <g transform="translate(60 104)">
          <rect width={236} height={304} rx={22} fill={`url(#${p}-panel)`} className={styles.stroked} filter={`url(#${p}-shadow)`} />
          <rect x={20} y={22} width={72} height={11} rx={5.5} className={styles.ink} opacity={0.85} />
          <circle cx={208} cy={28} r={4.5} className={styles.leaf} />
          <path d="M16 52H220" className={styles.line} />
          <g className={styles.pop} style={delay(0.25)}>
            <rect x={66} y={68} width={150} height={38} rx={15} className={styles.moss} />
            <rect x={82} y={82} width={96} height={9} rx={4.5} className={styles.barStrong} />
          </g>
          <g className={styles.pop} style={delay(0.4)}>
            <rect x={20} y={120} width={176} height={52} rx={15} className={styles.bar} />
            <rect x={36} y={134} width={128} height={8} rx={4} className={styles.barStrong} />
            <rect x={36} y={150} width={86} height={8} rx={4} className={styles.barStrong} />
          </g>
          <g className={styles.pop} style={delay(0.55)}>
            <rect x={20} y={186} width={124} height={32} rx={15} className={styles.bar} />
          </g>
          <rect x={16} y={250} width={204} height={38} rx={19} fill="none" className={styles.stroked} />
          <rect x={34} y={265} width={92} height={8} rx={4} className={styles.bar} />
          <circle cx={198} cy={269} r={14} fill={`url(#${p}-forest)`} />
          <path d="M192 269h12M199 263l6 6-6 6" className={styles.onGreen} strokeWidth={2.2} />
        </g>
        <g transform="translate(372 256)">
          <circle r={50} className={`${styles.lineLeaf} ${styles.pulse}`} />
          <circle r={50} className={`${styles.lineLeaf} ${styles.pulse}`} style={delay(1.4)} />
          <g className={styles.pop} style={delay(0.3)}>
            <circle r={46} fill={`url(#${p}-forest)`} filter={`url(#${p}-shadow)`} />
            <path d="M-8 -18L19 0L-8 18Z" className={styles.onGreenFill} />
          </g>
        </g>
        {[166, 340].map((y, index) => (
          <g key={y} transform={`translate(446 ${y - 38})`}>
            <g className={styles.pop} style={delay(0.5 + index * 0.15)}>
              <rect width={146} height={76} rx={18} fill={`url(#${p}-panel)`} className={styles.stroked} filter={`url(#${p}-shadow)`} />
              <circle cx={24} cy={26} r={6} className={running && index === 0 ? `${styles.leaf} ${styles.breathe}` : styles.faint} />
              <rect x={40} y={21} width={72} height={10} rx={5} className={styles.ink} opacity={0.8} />
              <rect x={24} y={46} width={98} height={8} rx={4} className={styles.bar} />
            </g>
          </g>
        ))}
      </g>
    </g>
  );
}

function Ready({ p, steps }: { p: string; steps: StepState[] }) {
  const total = steps.length;
  const done = steps.filter((step) => step === "done").length;
  const all = total > 0 && done === total;
  const labels = ["CLI", "Agent", "Running"];
  return (
    <g>
      <circle cx={CX} cy={CY} r={250} fill={`url(#${p}-halo)`} />
      <g className={styles.float}>
        <circle cx={CX} cy={CY} r={124} className={styles.track} />
        {done > 0 ? (
          <circle
            cx={CX}
            cy={CY}
            r={124}
            className={`${styles.arc} ${styles.draw}`}
            pathLength={1}
            strokeDasharray={`${done / total} 2`}
            transform={`rotate(-90 ${CX} ${CY})`}
            style={delay(0.3)}
          />
        ) : null}
        <circle cx={CX} cy={CY} r={96} fill={`url(#${p}-panel)`} className={styles.stroked} filter={`url(#${p}-shadow)`} />
        {all ? (
          <g transform={`translate(${CX} ${CY})`}>
            <path d="M-32 2l22 24 44-52" className={`${styles.leafStroke} ${styles.draw}`} pathLength={1} strokeDasharray={1} strokeWidth={9} style={delay(0.7)} />
          </g>
        ) : (
          <text x={CX} y={CY + 18} textAnchor="middle" className={styles.ink} style={{ font: "650 56px var(--font-sans)" }}>
            {done}/{total}
          </text>
        )}
        {[-150, -30, 90].map((degrees, index) => {
          const angle = (degrees * Math.PI) / 180;
          const inPlace = steps[index] === "done";
          return (
            <g key={degrees} transform={`translate(${CX + Math.cos(angle) * 176} ${CY + Math.sin(angle) * 176})`}>
              <g className={styles.pop} style={delay(0.5 + index * 0.12)}>
                <circle r={24} fill={inPlace ? `url(#${p}-forest)` : `url(#${p}-panel)`} className={inPlace ? undefined : styles.stroked} filter={`url(#${p}-shadow)`} />
                {inPlace ? <Check /> : <circle r={4.5} className={styles.faint} />}
                <text y={44} textAnchor="middle" className={styles.label}>
                  {labels[index]}
                </text>
              </g>
            </g>
          );
        })}
      </g>
    </g>
  );
}

export function TourArt({ id, state, steps, runtimes }: ArtProps) {
  const p = useId().replace(/:/g, "");
  return (
    <svg viewBox="20 40 600 440" className={styles.svg} aria-hidden="true" focusable="false">
      <Defs p={p} />
      {id === "welcome" ? (
        <Welcome p={p} runtimes={runtimes} />
      ) : id === "cli" ? (
        <Cli p={p} state={state} />
      ) : id === "agent" ? (
        <Agent p={p} state={state} />
      ) : id === "start" ? (
        <Start p={p} state={state} />
      ) : (
        <Ready p={p} steps={steps} />
      )}
    </svg>
  );
}
