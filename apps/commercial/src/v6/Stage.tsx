import React from "react";
import { interpolateColors } from "remotion";
import { ease, fade, fonts, mix, palette, ramp } from "./theme";
import { T } from "./timeline";
import {
  AGENTS,
  AUX,
  CHART,
  DASH,
  DATA,
  KPIS,
  PANEL,
  PANEL_HEADER_H,
  POINTER,
  TEST_GRID,
  WIRE_BAR,
  WIRE_BLOCKS,
  lerpRect,
  type Rect,
} from "./layout";
import { Pointer } from "./ui";

const polyLength = (pts: { x: number; y: number }[]): number => {
  let len = 0;
  for (let i = 1; i < pts.length; i++) {
    len += Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
  }
  return len;
};

/** Map normalised series values onto a plot rect. */
const plot = (values: number[], r: Rect, inset = 0): { x: number; y: number }[] => {
  const inner = r.h - inset * 2;
  const step = values.length > 1 ? r.w / (values.length - 1) : 0;
  return values.map((v, i) => ({
    x: r.x + i * step,
    y: r.y + inset + inner * (1 - v),
  }));
};

const line = (pts: { x: number; y: number }[]): string =>
  pts.map((p) => `${p.x.toFixed(2)},${p.y.toFixed(2)}`).join(" ");

/**
 * The agent stage and the dashboard it becomes.
 *
 * The two share one geometry: agent 01's three wireframe blocks become the three
 * KPI cards, its frame becomes the header band, agent 02's flow plot becomes the
 * main chart, and agent 03's check grid becomes the traffic bars. Because the
 * same rects move, the transformation reads as one system reorganising itself
 * rather than a cut to a different design.
 */
export const Stage: React.FC<{ frame: number }> = ({ frame }) => {
  const morph = ramp(frame, T.morph[0], T.morph[1], ease.move);

  // --- the transformation -----------------------------------------------------
  // The panels do not simply vanish: their frames drop to a ghost while the
  // components themselves keep moving, so the viewer can follow what becomes
  // what. The agent's identity (labels, status, rails) goes entirely.
  const frameFade = ramp(frame, T.bordersOut[0], T.bordersOut[1]);
  const agentFrame = 1 - 0.82 * frameFade;
  const agentChrome = 1 - frameFade;
  const cardFrame = ramp(frame, 448, 466);
  // Agent content leaves once its components are mid-flight; card content
  // arrives only at the reveal.
  const agentBody = 1 - ramp(frame, T.morph[0] + 12, T.morph[1]);
  const cardShell = ramp(frame, T.reveal, T.reveal + 12);

  const kpiValuesIn = ramp(frame, T.kpiValues[0], T.kpiValues[1], ease.arrive);
  const kpiSwap = ramp(frame, T.kpiChange[0], T.kpiChange[1], ease.move);
  const chartSwap = ramp(frame, T.chartMorph[0], T.chartMorph[1], ease.move);
  const auxIn = ramp(frame, T.auxFill[0], T.auxFill[1], ease.arrive);
  const auxSwap = ramp(frame, T.auxChange[0], T.auxChange[1], ease.move);
  const chartDraw = ramp(frame, T.chartDraw[0], T.chartDraw[1], ease.move);
  const selectorT = ramp(frame, T.selectorFlip[0], T.selectorFlip[1], ease.snap);

  // --- the three plate frames -------------------------------------------------
  const plates: Rect[] = [
    lerpRect(PANEL[0], DASH.header, morph),
    lerpRect(PANEL[1], DASH.chart, morph),
    lerpRect(PANEL[2], DASH.aux, morph),
  ];

  // --- agent 01: three wireframe blocks -> three KPI cards --------------------
  const kpiRects = WIRE_BLOCKS.map((b, i) => lerpRect(b, DASH.kpis[i], morph));

  // --- agent 02: flow plot -> the main chart ---------------------------------
  const dataPlotRect = lerpRect(
    { x: WIRE_BAR.x, y: 1084, w: WIRE_BAR.w, h: 148 },
    CHART.plot,
    morph,
  );

  // --- progress rails: three deliberately different rhythms ------------------
  const parallel = ramp(frame, T.parallel[0], T.parallel[1], ease.linear);
  const benefitRun = ramp(frame, T.progressRun[0], T.progressRun[1], ease.linear);
  /**
   * Each agent works at its own pace and starts from zero — the offsets delay
   * an agent rather than giving it a head start, so no panel ever shows work it
   * has not done.
   */
  const progress = (a: (typeof AGENTS)[number]) => {
    const raw = Math.min(1, parallel + benefitRun);
    const shifted = a.rhythm.offset >= 1 ? 0 : Math.max(0, (raw - a.rhythm.offset) / (1 - a.rhythm.offset));
    const stepped = a.rhythm.step > 0 ? Math.floor(shifted * 9) / 9 : shifted;
    return Math.max(0, Math.min(1, stepped));
  };

  /** How far a panel's own body has drawn itself in, independent of its work. */
  const presence = (i: number) => ramp(frame, T.panelIn[i] + 5, T.panelIn[i] + 34, ease.arrive);
  /** The plate itself: hidden until the panel lands. */
  const gate = (i: number) => ramp(frame, T.panelIn[i], T.panelIn[i] + 5, ease.arrive);

  const alignT = ramp(frame, T.alignSweep[0], T.alignSweep[1], ease.move);
  const reorderT = ramp(frame, T.reorder[0], T.reorder[1], ease.move);

  const pointerPhase = frame >= T.cursorMove[0] ? 1 : 0;
  const pointerT = ramp(frame, T.cursorMove[0], T.cursorMove[1], ease.move);
  const pointerPressed =
    frame >= T.click ? ramp(frame, T.click, T.click + 4, ease.snap) : 0;
  const px = mix(POINTER.from.x, POINTER.to.x, pointerT);
  const py = mix(POINTER.from.y, POINTER.to.y, pointerT);

  return (
    <>
      {/* ---- plate frames: agent panels dissolving into dashboard cards ---- */}
      {plates.map((r, i) => (
        <React.Fragment key={AGENTS[i].id}>
          <div
            style={{
              position: "absolute",
              left: r.x,
              top: r.y,
              width: r.w,
              height: r.h,
              border: `1px solid ${palette.border}`,
              backgroundColor: palette.surface,
              boxSizing: "border-box",
              opacity: agentFrame * gate(i),
              zIndex: 8,
            }}
          />
          <div
            style={{
              position: "absolute",
              left: r.x,
              top: r.y,
              width: r.w,
              height: r.h,
              border: `1px solid ${palette.border}`,
              backgroundColor: palette.surface,
              boxSizing: "border-box",
              opacity: cardFrame,
              zIndex: 8,
            }}
          />
        </React.Fragment>
      ))}

      {/* ---- the KPI cards: agent 01's three wireframe blocks, reassembled --- */}
      {/* These need their own plate, because their source frames are interior
          to panel 01 rather than a frame of its own. */}
      {kpiRects.map((r, i) => (
        <div
          key={`kpi-plate-${i}`}
          style={{
            position: "absolute",
            left: r.x,
            top: r.y,
            width: r.w,
            height: r.h,
            border: `1px solid ${palette.border}`,
            backgroundColor: palette.surface,
            boxSizing: "border-box",
            opacity: cardFrame,
            zIndex: 9,
          }}
        />
      ))}

      {/* ---- agent headers -------------------------------------------------- */}
      {plates.map((r, i) => {
        const agent = AGENTS[i];
        const op = agentChrome * gate(i);
        const entry = ramp(frame, T.panelIn[i], T.panelIn[i] + T.panelInDur, ease.snap);
        if (op <= 0.001) return null;
        // The header slides a few pixels further on entry, so the panel lands
        // with weight rather than simply appearing.
        const dy = (1 - entry) * 18;
        return (
          <div key={agent.id} style={{ position: "absolute", left: 0, top: 0, zIndex: 14 }}>
            <div
              style={{
                position: "absolute",
                left: r.x,
                top: r.y,
                width: r.w,
                height: PANEL_HEADER_H,
                borderBottom: `1px solid ${palette.border}`,
                opacity: op,
                transform: `translateY(${dy}px)`,
                boxSizing: "border-box",
                overflow: "hidden",
              }}
            >
              <div
                style={{
                  position: "absolute",
                  left: 24,
                  top: 18,
                  fontFamily: fonts.mono,
                  fontSize: 17,
                  letterSpacing: "0.16em",
                  color: palette.textSecondary,
                  opacity: 0.9,
                }}
              >
                {agent.index}
              </div>
              <div
                style={{
                  position: "absolute",
                  left: 152,
                  top: 14,
                  width: 1,
                  height: 28,
                  backgroundColor: palette.border,
                }}
              />
              <div
                style={{
                  position: "absolute",
                  left: 178,
                  top: 12,
                  fontFamily: fonts.display,
                  fontWeight: 700,
                  fontSize: 27,
                  letterSpacing: "0.02em",
                  color: palette.text,
                }}
              >
                {agent.role}
              </div>
              <div
                style={{
                  position: "absolute",
                  right: 22,
                  top: 13,
                  height: 30,
                  padding: "0 12px",
                  display: "flex",
                  alignItems: "center",
                  border: `1px solid ${palette.border}`,
                  backgroundColor: palette.elevated,
                  boxSizing: "border-box",
                }}
              >
                <div
                  style={{
                    width: 6,
                    height: 6,
                    backgroundColor: progress(agent) > 0.2 ? palette.highlight : palette.border,
                    marginRight: 9,
                  }}
                />
                <span
                  style={{
                    fontFamily: fonts.mono,
                    fontSize: 16,
                    letterSpacing: "0.1em",
                    color: palette.textSecondary,
                    whiteSpace: "nowrap",
                  }}
                >
                  {agent.status}
                </span>
              </div>
            </div>
            {/* progress rail along the panel's bottom edge */}
            <div
              style={{
                position: "absolute",
                left: r.x,
                top: r.y + r.h - 3,
                width: r.w,
                height: 3,
                backgroundColor: palette.border,
                opacity: op * 0.7,
                zIndex: 15,
              }}
            >
              <div
                style={{
                  width: `${progress(agent) * 100}%`,
                  height: "100%",
                  backgroundColor: palette.highlight,
                }}
              />
            </div>
          </div>
        );
      })}

      {/* ---- agent 01 body: wireframe blocks -------------------------------- */}
      {agentBody > 0.001
        ? kpiRects.map((r, i) => {
            const entry = ramp(
              frame,
              T.panelIn[0] + 6 + i * 3,
              T.panelIn[0] + 20 + i * 3,
              ease.arrive,
            );
            const t = Math.max(entry, reorderT * 0.9);
            const barW = (r.w - 40) * (0.5 + i * 0.16);
            return (
              <div
                key={`wire-${i}`}
                style={{
                  position: "absolute",
                  left: r.x,
                  top: r.y,
                  width: r.w,
                  height: r.h,
                  border: `1px solid ${palette.border}`,
                  backgroundColor: palette.elevated,
                  boxSizing: "border-box",
                  opacity: agentBody * entry,
                  transform: `translateY(${(1 - entry) * 14}px)`,
                  zIndex: 12,
                }}
              >
                <div
                  style={{
                    position: "absolute",
                    left: 18,
                    top: 20,
                    width: barW * t,
                    height: 10,
                    backgroundColor: palette.textSecondary,
                    opacity: 0.75,
                  }}
                />
                <div
                  style={{
                    position: "absolute",
                    left: 18,
                    top: 46,
                    width: (r.w - 60) * t,
                    height: 6,
                    backgroundColor: palette.textSecondary,
                    opacity: 0.42,
                  }}
                />
                <div
                  style={{
                    position: "absolute",
                    left: 18,
                    top: 62,
                    width: (r.w - 110) * t,
                    height: 6,
                    backgroundColor: palette.textSecondary,
                    opacity: 0.28,
                  }}
                />
                <div
                  style={{
                    position: "absolute",
                    left: 18,
                    top: r.h - 42,
                    width: (r.w - 36) * progress(AGENTS[0]),
                    height: 4,
                    backgroundColor: palette.highlight,
                    opacity: 0.75,
                  }}
                />
              </div>
            );
          })
        : null}
      {/* the thin bar above them, which simply fades */}
      {agentBody > 0.001 ? (
        <div
          style={{
            position: "absolute",
            left: WIRE_BAR.x,
            top: WIRE_BAR.y,
            width: WIRE_BAR.w * ramp(frame, T.panelIn[0] + 4, T.panelIn[0] + 16, ease.arrive),
            height: WIRE_BAR.h,
            backgroundColor: palette.border,
            opacity: agentBody * 0.6,
            zIndex: 12,
          }}
        />
      ) : null}

      {/* ---- agent 02 body: nodes and a rising flow ------------------------- */}
      {agentBody > 0.001 ? (
        <svg
          width={1080}
          height={1920}
          viewBox="0 0 1080 1920"
          style={{ position: "absolute", left: 0, top: 0, zIndex: 12, opacity: agentBody }}
        >
          {(() => {
            const base = [0.18, 0.34, 0.26, 0.48, 0.4, 0.66, 0.82];
            // During the parallel beat the flow keeps processing: a shallow
            // wave travels through the nodes rather than the line simply sitting.
            const vals = base.map(
              (v, i) =>
                v + parallel * 0.07 * Math.sin(frame / 4.5 + i * 1.1),
            );
            const pts = plot(vals, dataPlotRect, 16);
            const len = polyLength(pts);
            const shown = Math.max(0, Math.min(1, Math.max(presence(1), parallel)));
            return (
              <>
                <polyline
                  points={line(pts)}
                  fill="none"
                  stroke={palette.highlight}
                  strokeWidth={2}
                  strokeDasharray={`${len} ${len}`}
                  strokeDashoffset={len * (1 - shown)}
                />
                {pts.map((p, i) => (
                  <rect
                    key={i}
                    x={p.x - 4}
                    y={p.y - 4}
                    width={8}
                    height={8}
                    fill={i === pts.length - 1 ? palette.lightGreen : palette.forest}
                    opacity={shown > i / pts.length ? 1 : 0}
                  />
                ))}
              </>
            );
          })()}
        </svg>
      ) : null}

      {/* ---- agent 03 body: check grid ------------------------------------- */}
      {agentBody > 0.001
        ? Array.from({ length: TEST_GRID.rows }).map((_, row) =>
            Array.from({ length: TEST_GRID.cols }).map((__, col) => {
              const idx = row * TEST_GRID.cols + col;
              const cellW = TEST_GRID.w / TEST_GRID.cols;
              const x = TEST_GRID.x + col * cellW;
              const y = TEST_GRID.y + row * 44;
              // The grid fills in sequence as the panel lands, then each cell
              // lights when its check actually runs.
              const shown = presence(2) * 12 > idx;
              const on = parallel * 13 > idx + 0.4;
              const t = Math.max(shown ? 1 : 0, reorderT);
              return (
                <div
                  key={`cell-${idx}`}
                  style={{
                    position: "absolute",
                    left: x,
                    top: y,
                    width: cellW - 26,
                    height: 32,
                    border: `1px solid ${on ? palette.forest : palette.border}`,
                    backgroundColor: on ? palette.elevated : "transparent",
                    boxSizing: "border-box",
                    opacity: agentBody * t,
                    zIndex: 12,
                  }}
                >
                  <div
                    style={{
                      position: "absolute",
                      left: 12,
                      top: 13,
                      width: on ? 14 : 0,
                      height: 6,
                      borderLeft: `2px solid ${palette.lightGreen}`,
                      borderBottom: `2px solid ${palette.lightGreen}`,
                      transform: "rotate(-45deg)",
                      opacity: on ? 0.95 : 0,
                    }}
                  />
                  <div
                    style={{
                      position: "absolute",
                      right: 12,
                      top: 14,
                      width: 30,
                      height: 4,
                      backgroundColor: palette.border,
                    }}
                  />
                </div>
              );
            }),
          )
        : null}

      {/* ---- the alignment sweep (benefit 02) ------------------------------ */}
      {alignT > 0 && alignT < 1 ? (
        <div
          style={{
            position: "absolute",
            left: PANEL[0].x,
            top: 1370,
            width: PANEL[0].w * alignT,
            height: 1,
            backgroundColor: palette.lightGreen,
            opacity: 0.85,
            zIndex: 30,
          }}
        />
      ) : null}
      {frame >= T.alignSweep[1] && frame < T.benefits[2].out[1] ? (
        <div
          style={{
            position: "absolute",
            left: PANEL[0].x,
            top: 1370,
            width: PANEL[0].w,
            height: 1,
            backgroundColor: palette.lightGreen,
            opacity: 0.32,
            zIndex: 30,
          }}
        />
      ) : null}

      {/* ================= DASHBOARD CONTENT ================================ */}

      {/* header band */}
      {cardShell > 0.001 ? (
        <>
          <div
            style={{
              position: "absolute",
              left: DASH.header.x + 26,
              top: DASH.header.y + 20,
              fontFamily: fonts.display,
              fontWeight: 700,
              fontSize: 34,
              letterSpacing: "0.03em",
              color: palette.text,
              opacity: cardShell * fade(frame, T.titleIn[0], T.titleIn[1]),
              zIndex: 16,
            }}
          >
            PRODUCT ANALYTICS
          </div>
          <div
            style={{
              position: "absolute",
              right: 1080 - (DASH.header.x + DASH.header.w) + 26,
              top: DASH.header.y + 26,
              height: 28,
              padding: "0 11px",
              display: "flex",
              alignItems: "center",
              border: `1px solid ${palette.forest}`,
              backgroundColor: palette.elevated,
              opacity: cardShell * fade(frame, T.titleIn[0] + 4, T.titleIn[1] + 4),
              boxSizing: "border-box",
              zIndex: 16,
            }}
          >
            <span
              style={{
                fontFamily: fonts.mono,
                fontSize: 15,
                letterSpacing: "0.14em",
                color: palette.lightGreen,
              }}
            >
              DEMO DATA
            </span>
          </div>
        </>
      ) : null}

      {/* KPI cards */}
      {cardShell > 0.001
        ? DASH.kpis.map((r, i) => {
            const kpi = KPIS[i];
            const value = DATA.a.values[i] * kpiValuesIn + (DATA.b.values[i] - DATA.a.values[i]) * kpiSwap;
            const label = i === 0 ? "ACTIVE USERS" : kpi.label;
            return (
              <div key={kpi.label} style={{ position: "absolute", left: 0, top: 0, zIndex: 16 }}>
                <div
                  style={{
                    position: "absolute",
                    left: r.x + 22,
                    top: r.y + 22,
                    fontFamily: fonts.mono,
                    fontSize: 15,
                    letterSpacing: "0.1em",
                    color: palette.textSecondary,
                    whiteSpace: "nowrap",
                    opacity: cardShell * fade(frame, T.titleIn[0] + 6, T.titleIn[1] + 6),
                  }}
                >
                  {label}
                </div>
                <div
                  style={{
                    position: "absolute",
                    left: r.x + 22,
                    top: r.y + 58,
                    fontFamily: fonts.display,
                    fontWeight: 700,
                    fontSize: 52,
                    letterSpacing: "-0.02em",
                    color: palette.text,
                    opacity: cardShell * fade(frame, T.kpiValues[0], T.kpiValues[0] + 8),
                  }}
                >
                  {kpi.format(value)}
                </div>
                {/* placeholder rule shown while the dashboard is still incomplete */}
                <div
                  style={{
                    position: "absolute",
                    left: r.x + 22,
                    top: r.y + 128,
                    width: r.w - 44,
                    height: 1,
                    backgroundColor: palette.border,
                    opacity: cardShell * (1 - kpiValuesIn) * 0.9,
                  }}
                />
                <div
                  style={{
                    position: "absolute",
                    left: r.x + 22,
                    top: r.y + 136,
                    fontFamily: fonts.mono,
                    fontSize: 14,
                    letterSpacing: "0.1em",
                    color: palette.textSecondary,
                    opacity: cardShell * kpiValuesIn * 0.75,
                  }}
                >
                  {kpi.caption}
                </div>
              </div>
            );
          })
        : null}

      {/* chart card interior */}
      {cardShell > 0.001 ? (
        <>
          <div
            style={{
              position: "absolute",
              left: DASH.chart.x + 30,
              top: DASH.chart.y + 26,
              fontFamily: fonts.mono,
              fontSize: 17,
              letterSpacing: "0.14em",
              color: palette.textSecondary,
              opacity: cardShell * fade(frame, T.titleIn[0] + 8, T.titleIn[1] + 8),
              zIndex: 16,
            }}
          >
            {CHART.title}
          </div>
          <svg
            width={1080}
            height={1920}
            viewBox="0 0 1080 1920"
            style={{ position: "absolute", left: 0, top: 0, zIndex: 15 }}
          >
            {/* Grid. Shown with the card shell rather than the content, so the
                axes are there before the data is — structure, not a blank box. */}
            {[0, 0.5, 1].map((g) => (
              <line
                key={g}
                x1={CHART.plot.x}
                y1={CHART.plot.y + CHART.plot.h * g}
                x2={CHART.plot.x + CHART.plot.w}
                y2={CHART.plot.y + CHART.plot.h * g}
                stroke={palette.border}
                strokeWidth={1}
                opacity={cardFrame * 0.85}
              />
            ))}
            {(() => {
              const pts = plot(
                DATA.a.chart.map((v, i) => mix(v, DATA.b.chart[i], chartSwap)),
                CHART.plot,
                14,
              );
              const len = polyLength(pts);
              return (
                <>
                  <polyline
                    points={line(pts)}
                    fill="none"
                    stroke={palette.highlight}
                    strokeWidth={3}
                    strokeLinejoin="round"
                    strokeDasharray={`${len} ${len}`}
                    strokeDashoffset={len * (1 - chartDraw)}
                  />
                  {pts.map((p, i) => (
                    <rect
                      key={i}
                      x={p.x - 5}
                      y={p.y - 5}
                      width={10}
                      height={10}
                      fill={palette.bg}
                      stroke={palette.lightGreen}
                      strokeWidth={2}
                      opacity={chartDraw > i / pts.length ? cardShell : 0}
                    />
                  ))}
                </>
              );
            })()}
          </svg>
          {/* x labels */}
          {DATA.a.labels.map((lb, i) => {
            const x = CHART.plot.x + (CHART.plot.w / 3) * i;
            return (
              <div
                key={lb}
                style={{
                  position: "absolute",
                  left: x - 40,
                  top: CHART.labelY,
                  width: 80,
                  textAlign: "center",
                  fontFamily: fonts.mono,
                  fontSize: 15,
                  letterSpacing: "0.1em",
                  color: palette.textSecondary,
                  opacity: cardShell * chartDraw * 0.85,
                  zIndex: 16,
                }}
              >
                {chartSwap > 0.5 ? DATA.b.labels[i] : lb}
              </div>
            );
          })}
        </>
      ) : null}

      {/* period selector */}
      {cardShell > 0.001 ? (
        <>
          {CHART.periods.map((p, i) => {
            const x = CHART.selector.x + i * (CHART.selector.w + 11);
            const selected7 = i === 0 ? 1 - selectorT : 0;
            const selected30 = i === 1 ? selectorT : 0;
            const active = selected7 + selected30;
            return (
              <div
                key={p}
                style={{
                  position: "absolute",
                  left: x,
                  top: CHART.selector.y,
                  width: CHART.selector.w,
                  height: CHART.selector.h,
                  border: `1px solid ${
                    interpolateColors(active, [0, 1], [palette.border, palette.highlight])
                  }`,
                  backgroundColor: interpolateColors(active, [0, 1], [palette.elevated, palette.forest]),
                  boxSizing: "border-box",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  opacity: cardShell * fade(frame, T.titleIn[0] + 10, T.titleIn[1] + 10),
                  zIndex: 16,
                }}
              >
                <span
                  style={{
                    fontFamily: fonts.mono,
                    fontSize: 16,
                    letterSpacing: "0.08em",
                    color: interpolateColors(active, [0, 1], [palette.textSecondary, palette.text]),
                  }}
                >
                  {p}
                </span>
              </div>
            );
          })}
        </>
      ) : null}

      {/* aux card: traffic bars */}
      {cardShell > 0.001 ? (
        <>
          <div
            style={{
              position: "absolute",
              left: AUX.labelX,
              top: DASH.aux.y + 24,
              fontFamily: fonts.mono,
              fontSize: 17,
              letterSpacing: "0.14em",
              color: palette.textSecondary,
              opacity: cardShell * fade(frame, T.titleIn[0] + 12, T.titleIn[1] + 12),
              zIndex: 16,
            }}
          >
            {AUX.title}
          </div>
          {AUX.rows.map((r, i) => {
            const v = DATA.a.aux[i] * auxIn + (DATA.b.aux[i] - DATA.a.aux[i]) * auxSwap;
            return (
              <div key={r} style={{ position: "absolute", left: 0, top: 0, zIndex: 16 }}>
                <div
                  style={{
                    position: "absolute",
                    left: AUX.labelX,
                    top: AUX.firstY + i * AUX.rowStep - 6,
                    fontFamily: fonts.mono,
                    fontSize: 15,
                    letterSpacing: "0.1em",
                    color: palette.textSecondary,
                    opacity: cardShell * auxIn * 0.9,
                  }}
                >
                  {r}
                </div>
                <div
                  style={{
                    position: "absolute",
                    left: AUX.trackX,
                    top: AUX.firstY + i * AUX.rowStep,
                    width: AUX.trackW,
                    height: AUX.barH,
                    backgroundColor: palette.elevated,
                    opacity: cardFrame * 0.9,
                  }}
                />
                <div
                  style={{
                    position: "absolute",
                    left: AUX.trackX,
                    top: AUX.firstY + i * AUX.rowStep,
                    width: AUX.trackW * v,
                    height: AUX.barH,
                    backgroundColor: i === 0 ? palette.highlight : palette.forest,
                    opacity: cardShell,
                  }}
                />
              </div>
            );
          })}
        </>
      ) : null}

      {/* click ripple */}
      {frame >= T.click && frame <= T.clickRing[1] ? (
        <div
          style={{
            position: "absolute",
            left: POINTER.to.x - 14,
            top: POINTER.to.y - 14,
            width: 28,
            height: 28,
            border: `2px solid ${palette.lightGreen}`,
            borderRadius: "50%",
            boxSizing: "border-box",
            transform: `scale(${1 + ramp(frame, T.clickRing[0], T.clickRing[1], ease.out) * 5})`,
            opacity: (1 - ramp(frame, T.clickRing[0], T.clickRing[1])) * 0.7,
            zIndex: 39,
          }}
        />
      ) : null}

      {pointerPhase ? (
        <Pointer
          x={px}
          y={py}
          opacity={frame < T.stabilized ? 0 : 1}
          pressed={pointerPressed}
        />
      ) : null}
    </>
  );
};
