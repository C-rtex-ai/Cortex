import React from "react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { palette, fonts, SAFE, ease, animate } from "../theme";
import { HeaderKicker } from "../components/HeaderKicker";

export const Scene3Mechanics: React.FC = () => {
  const frame = useCurrentFrame();

  // Part 1 vs Part 2 transition at frame 175
  const isPart2 = frame >= 175;

  // Header
  const kickerOpacity = animate(frame, 0, 20, [0, 1], ease.arrive);

  // Part 1 animations (Runtimes & Tasks)
  const p1Opacity = isPart2
    ? animate(frame, 175, 195, [1, 0], ease.arrive)
    : animate(frame, 5, 25, [0, 1], ease.arrive);
  const p1Y = animate(frame, 5, 30, [25, 0], ease.arrive);

  // Part 2 animations (MCP & Skills)
  const p2Opacity = isPart2 ? animate(frame, 185, 205, [0, 1], ease.arrive) : 0;
  const p2Y = isPart2 ? animate(frame, 185, 210, [25, 0], ease.arrive) : 0;

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        overflow: "hidden",
      }}
    >
      {/* Background digital grid */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          backgroundImage: `
            linear-gradient(to right, rgba(42, 46, 43, 0.2) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(42, 46, 43, 0.2) 1px, transparent 1px)
          `,
          backgroundSize: "60px 60px",
          backgroundPosition: "center center",
          maskImage: "radial-gradient(ellipse 80% 80% at 50% 50%, black 40%, transparent 90%)",
        }}
      />

      {/* Header kicker */}
      <HeaderKicker
        step="03"
        label={isPart2 ? "SYSTEM ARCHITECTURE" : "RUNTIME & TASKS"}
        opacity={kickerOpacity}
      />

      {/* PART 1: RUNTIMES & TASKS (frames 0 - 180) */}
      {!isPart2 && (
        <div
          style={{
            position: "absolute",
            top: SAFE.top + 50,
            left: SAFE.left,
            right: SAFE.right,
            display: "flex",
            flexDirection: "column",
            gap: 20,
            opacity: p1Opacity,
            transform: `translateY(${p1Y}px)`,
            zIndex: 40,
          }}
        >
          {/* Headline */}
          <div
            style={{
              fontFamily: fonts.display,
              fontSize: 48,
              fontWeight: 700,
              color: palette.text,
              letterSpacing: "-0.03em",
              lineHeight: 1.05,
            }}
          >
            ONE CONTROL PLANE.
            <br />
            <span style={{ color: palette.brandAccent }}>
              MULTIPLE RUNTIMES.
            </span>
          </div>

          {/* PILLAR 1: RUNTIMES ADAPTERS */}
          <div
            style={{
              backgroundColor: palette.surface,
              border: `1px solid ${palette.border}`,
              borderRadius: 8,
              padding: "18px 20px",
              display: "flex",
              flexDirection: "column",
              gap: 12,
              boxShadow: "0 8px 24px rgba(0,0,0,0.5)",
            }}
          >
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
              }}
            >
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.brandAccent,
                  letterSpacing: "0.15em",
                  fontWeight: 600,
                }}
              >
                01 · RUNTIME ADAPTERS
              </span>
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.terminalGreen,
                  backgroundColor: "rgba(0,0,0,0.4)",
                  padding: "2px 6px",
                  borderRadius: 3,
                  border: `1px solid ${palette.border}`,
                }}
              >
                VERIFIED V1.5
              </span>
            </div>

            <div
              style={{
                display: "flex",
                gap: 8,
              }}
            >
              {[
                { name: "Claude Code", strat: "persistent / conpty" },
                { name: "Codex", strat: "per_turn / resume" },
                { name: "OpenCode", strat: "acp socket" },
              ].map((rt, i) => (
                <div
                  key={i}
                  style={{
                    flex: 1,
                    backgroundColor: palette.surfaceElevated,
                    border: `1px solid ${palette.borderHighlight}`,
                    borderRadius: 6,
                    padding: "10px 12px",
                    display: "flex",
                    flexDirection: "column",
                    gap: 4,
                  }}
                >
                  <span
                    style={{
                      fontFamily: fonts.sans,
                      fontSize: 13,
                      fontWeight: 600,
                      color: palette.text,
                    }}
                  >
                    {rt.name}
                  </span>
                  <span
                    style={{
                      fontFamily: fonts.mono,
                      fontSize: 10,
                      color: palette.textMuted,
                    }}
                  >
                    {rt.strat}
                  </span>
                </div>
              ))}
            </div>

            <div
              style={{
                fontFamily: fonts.sans,
                fontSize: 13,
                color: palette.textMuted,
                lineHeight: 1.4,
              }}
            >
              Uniform abstraction: The Core never touches CLI flags or formats.
              Each runtime exposes declared capabilities and standardized events.
            </div>
          </div>

          {/* PILLAR 2: TASK GRAPH & IMMUTABLE ATTEMPTS */}
          <div
            style={{
              backgroundColor: palette.surface,
              border: `1px solid ${palette.brandGreenLight}`,
              borderRadius: 8,
              padding: "18px 20px",
              display: "flex",
              flexDirection: "column",
              gap: 12,
              boxShadow: `0 8px 24px rgba(0,0,0,0.5), 0 0 16px rgba(61, 214, 140, 0.1)`,
            }}
          >
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
              }}
            >
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.brandAccent,
                  letterSpacing: "0.15em",
                  fontWeight: 600,
                }}
              >
                02 · TASK GRAPH &amp; RETRIES
              </span>
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.brandAccent,
                  backgroundColor: "rgba(0,0,0,0.4)",
                  padding: "2px 6px",
                  borderRadius: 3,
                  border: `1px solid ${palette.border}`,
                }}
              >
                PARALLEL QUEUE
              </span>
            </div>

            <div
              style={{
                fontFamily: fonts.mono,
                fontSize: 12,
                color: palette.text,
                backgroundColor: palette.surfaceElevated,
                padding: "10px 14px",
                borderRadius: 4,
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
                border: `1px solid ${palette.border}`,
              }}
            >
              <span>Task ≠ Agent ≠ Process</span>
              <span style={{ color: palette.terminalGreen }}>
                DAG · AUTO-RETRY · BACKOFF
              </span>
            </div>

            <div
              style={{
                fontFamily: fonts.sans,
                fontSize: 13,
                color: palette.textMuted,
                lineHeight: 1.4,
              }}
            >
              Work survives process crashes. Every retry creates an immutable
              Execution attempt without losing task state or history.
            </div>
          </div>
        </div>
      )}

      {/* PART 2: MCP SERVER & GLOBAL SKILLS (frames 175 - 360) */}
      {isPart2 && (
        <div
          style={{
            position: "absolute",
            top: SAFE.top + 50,
            left: SAFE.left,
            right: SAFE.right,
            display: "flex",
            flexDirection: "column",
            gap: 20,
            opacity: p2Opacity,
            transform: `translateY(${p2Y}px)`,
            zIndex: 40,
          }}
        >
          {/* Headline */}
          <div
            style={{
              fontFamily: fonts.display,
              fontSize: 48,
              fontWeight: 700,
              color: palette.text,
              letterSpacing: "-0.03em",
              lineHeight: 1.05,
            }}
          >
            PROGRAMMATIC CONTROL.
            <br />
            <span style={{ color: palette.brandAccent }}>
              SHARED CAPABILITIES.
            </span>
          </div>

          {/* PILLAR 3: NATIVE MCP SERVER */}
          <div
            style={{
              backgroundColor: palette.surface,
              border: `1px solid ${palette.border}`,
              borderRadius: 8,
              padding: "18px 20px",
              display: "flex",
              flexDirection: "column",
              gap: 12,
              boxShadow: "0 8px 24px rgba(0,0,0,0.5)",
            }}
          >
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
              }}
            >
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.brandAccent,
                  letterSpacing: "0.15em",
                  fontWeight: 600,
                }}
              >
                03 · NATIVE MCP SERVER
              </span>
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.terminalGreen,
                  backgroundColor: "rgba(0,0,0,0.4)",
                  padding: "2px 6px",
                  borderRadius: 3,
                  border: `1px solid ${palette.border}`,
                }}
              >
                127.0.0.1:47821
              </span>
            </div>

            <div
              style={{
                fontFamily: fonts.mono,
                fontSize: 12,
                color: palette.text,
                backgroundColor: palette.surfaceElevated,
                padding: "10px 14px",
                borderRadius: 4,
                border: `1px solid ${palette.border}`,
                display: "flex",
                flexWrap: "wrap",
                gap: 8,
              }}
            >
              {[
                "list_tasks",
                "create_objective",
                "get_task_status",
                "start_agent",
                "OAuth 2.1",
              ].map((tool, i) => (
                <span
                  key={i}
                  style={{
                    backgroundColor: palette.surfaceSubtle,
                    padding: "2px 8px",
                    borderRadius: 3,
                    border: `1px solid ${palette.borderHighlight}`,
                    color: i === 4 ? palette.terminalCyan : palette.brandAccent,
                  }}
                >
                  {tool}
                </span>
              ))}
            </div>

            <div
              style={{
                fontFamily: fonts.sans,
                fontSize: 13,
                color: palette.textMuted,
                lineHeight: 1.4,
              }}
            >
              External tools and agents control Cortex programmatically over the
              same use cases as the desktop UI, backed by session-level authorization.
            </div>
          </div>

          {/* PILLAR 4: GLOBAL SKILLS */}
          <div
            style={{
              backgroundColor: palette.surface,
              border: `1px solid ${palette.brandGreenLight}`,
              borderRadius: 8,
              padding: "18px 20px",
              display: "flex",
              flexDirection: "column",
              gap: 12,
              boxShadow: `0 8px 24px rgba(0,0,0,0.5), 0 0 16px rgba(61, 214, 140, 0.1)`,
            }}
          >
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
              }}
            >
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.brandAccent,
                  letterSpacing: "0.15em",
                  fontWeight: 600,
                }}
              >
                04 · GLOBAL SKILLS ENGINE
              </span>
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 11,
                  color: palette.brandAccent,
                  backgroundColor: "rgba(0,0,0,0.4)",
                  padding: "2px 6px",
                  borderRadius: 3,
                  border: `1px solid ${palette.border}`,
                }}
              >
                SCOPED INJECTION
              </span>
            </div>

            <div
              style={{
                fontFamily: fonts.mono,
                fontSize: 12,
                color: palette.text,
                backgroundColor: palette.surfaceElevated,
                padding: "10px 14px",
                borderRadius: 4,
                display: "flex",
                justifyContent: "space-between",
                border: `1px solid ${palette.border}`,
              }}
            >
              <span>skill.json manifest</span>
              <span style={{ color: palette.terminalGreen }}>
                Global → Project → Runtime
              </span>
            </div>

            <div
              style={{
                fontFamily: fonts.sans,
                fontSize: 13,
                color: palette.textMuted,
                lineHeight: 1.4,
              }}
            >
              Centrally configured skills and policies automatically delivered
              into Claude Code, Codex, and OpenCode with zero manual copying.
            </div>
          </div>
        </div>
      )}

      {/* Bottom Editorial Banner */}
      <div
        style={{
          position: "absolute",
          bottom: SAFE.bottom,
          left: SAFE.left,
          right: SAFE.right,
          backgroundColor: palette.surfaceElevated,
          border: `1px solid ${palette.border}`,
          borderRadius: 8,
          padding: "16px 20px",
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
        }}
      >
        <span
          style={{
            fontFamily: fonts.mono,
            fontSize: 12,
            color: palette.brandAccent,
            fontWeight: 600,
            letterSpacing: "0.1em",
          }}
        >
          {isPart2 ? "● PILLARS 03 & 04 / 04" : "● PILLARS 01 & 02 / 04"}
        </span>
        <span
          style={{
            fontFamily: fonts.mono,
            fontSize: 12,
            color: palette.textMuted,
          }}
        >
          ALL VERIFIED IN CORTEX V1.5
        </span>
      </div>
    </AbsoluteFill>
  );
};
