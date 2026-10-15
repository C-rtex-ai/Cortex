import React from "react";
import { AbsoluteFill, useCurrentFrame, useVideoConfig } from "remotion";
import { palette, fonts, ease, animate } from "../theme";
import { TerminalWindow } from "../components/TerminalWindow";

export const Scene3TabMonster: React.FC = () => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();

  // 1. Initial Monster Assembly (frames 0 - 35)
  // Windows snap together into creature form
  const assembleProgress = animate(frame, 0, 35, [0, 1], ease.overshoot);

  // 2. Continuous Monster Breathing & Stomping (frames 20 - 165)
  const isFrozen = frame >= 170;
  const cycleTime = (frame / fps) * 2.2;
  const bodyBobY = isFrozen ? 0 : Math.sin(cycleTime) * 14;
  const bodyTilt = isFrozen ? 0 : Math.sin(cycleTime * 0.5) * 2.5;

  // 3. Left arm (The Spawner) frantic flapping
  const leftArmAngle = isFrozen ? -15 : -25 + Math.sin(cycleTime * 1.8) * 20;
  const leftForearmAngle = isFrozen ? 20 : 30 + Math.cos(cycleTime * 1.8) * 25;

  // 4. Right arm (The Sweeper) pushing down
  const rightArmAngle = isFrozen ? 15 : 20 + Math.sin(cycleTime * 1.5) * 18;
  const rightForearmAngle = isFrozen ? -20 : -35 + Math.cos(cycleTime * 1.5) * 20;

  // 5. Spawned mini tabs bursting out from left arm (frames 50 - 150)
  const spawn1 = animate(frame, 55, 80, [0, 1], ease.overshoot);
  const spawn2 = animate(frame, 85, 110, [0, 1], ease.overshoot);
  const spawn3 = animate(frame, 115, 140, [0, 1], ease.overshoot);

  // 6. Tiny Arrow Cursor trying to close [X] (frames 70 - 130)
  const cursorX = animate(frame, 70, 105, [750, 0], ease.smooth);
  const cursorY = animate(frame, 70, 105, [450, 18], ease.smooth);
  const cursorClicked = frame >= 105 && frame < 118;
  const cursorScale = cursorClicked ? 0.8 : 1.0;

  // 7. Click explosion: 4 extra windows burst out! (frames 105 - 160)
  const burstProgress = animate(frame, 105, 135, [0, 1], ease.overshoot);
  const monsterScale = animate(frame, 105, 150, [1.0, 1.25], ease.overshoot);

  // 8. The Deadpan Stare Turn (frames 165 - 225)
  // Head rotates from angled to dead-center (0 deg)
  const stareHeadAngle = animate(frame, 165, 185, [bodyTilt, 0], ease.smooth);
  const eyeBlink = frame >= 195 && frame <= 205;

  // On-screen typography
  const textOpacity = animate(frame, 20, 45, [0, 1], ease.arrive);
  const punchlineOpacity = animate(frame, 150, 175, [0, 1], ease.arrive);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        perspective: 1400,
        overflow: "hidden",
      }}
    >
      {/* Background digital void with pulsing grid */}
      <div
        style={{
          position: "absolute",
          inset: -200,
          backgroundImage: `
            linear-gradient(to right, rgba(42, 46, 43, 0.2) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(42, 46, 43, 0.2) 1px, transparent 1px)
          `,
          backgroundSize: "80px 80px",
          transform: `scale(${monsterScale})`,
          maskImage: "radial-gradient(ellipse 75% 75% at 50% 50%, black 30%, transparent 80%)",
        }}
      />

      {/* Main Tab Monster Rig */}
      <div
        style={{
          position: "relative",
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          transformStyle: "preserve-3d",
          transform: `
            scale(${assembleProgress * monsterScale})
            translateY(${bodyBobY}px)
            rotateZ(${isFrozen ? 0 : bodyTilt}deg)
          `,
          zIndex: 10,
        }}
      >
        {/* MONSTER HEAD */}
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            transform: `rotateZ(${stareHeadAngle}deg)`,
            marginBottom: -20,
            zIndex: 40,
          }}
        >
          {/* Horns / Tab array on top */}
          <div
            style={{
              display: "flex",
              gap: 4,
              marginBottom: 4,
            }}
          >
            {["tab_99+", "untitled_3", "scratchpad.ts", "tmp_fix", "run.sh"].map(
              (tab, i) => (
                <div
                  key={i}
                  style={{
                    backgroundColor: palette.surfaceElevated,
                    border: `1px solid ${palette.border}`,
                    borderBottom: "none",
                    borderRadius: "4px 4px 0 0",
                    padding: "3px 8px",
                    fontFamily: fonts.mono,
                    fontSize: 10,
                    color: i === 0 ? palette.terminalRed : palette.textMuted,
                    transform: `translateY(${Math.sin(frame * 0.1 + i) * 3}px)`,
                  }}
                >
                  {tab}
                </div>
              )
            )}
          </div>

          {/* Eyes: Two side-by-side terminal windows */}
          <div style={{ display: "flex", gap: 14 }}>
            {/* Left Eye */}
            <TerminalWindow
              title="EYE_L — zsh"
              width={160}
              height={100}
              style={{
                boxShadow: "0 10px 30px rgba(0,0,0,0.8), 0 0 0 1px #2A2E2B",
                transform: "rotateZ(-4deg)",
              }}
            >
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  height: "100%",
                }}
              >
                {eyeBlink ? (
                  <div
                    style={{
                      width: 40,
                      height: 4,
                      backgroundColor: palette.brandAccent,
                      borderRadius: 2,
                    }}
                  />
                ) : (
                  <div
                    style={{
                      fontFamily: fonts.mono,
                      fontSize: 22,
                      fontWeight: 700,
                      color: palette.brandAccent,
                      textShadow: "0 0 12px rgba(61, 214, 140, 0.6)",
                    }}
                  >
                    &gt; ▋
                  </div>
                )}
              </div>
            </TerminalWindow>

            {/* Right Eye */}
            <TerminalWindow
              title="EYE_R — zsh"
              width={160}
              height={100}
              style={{
                boxShadow: "0 10px 30px rgba(0,0,0,0.8), 0 0 0 1px #2A2E2B",
                transform: "rotateZ(4deg)",
              }}
            >
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  height: "100%",
                }}
              >
                {eyeBlink ? (
                  <div
                    style={{
                      width: 40,
                      height: 4,
                      backgroundColor: palette.brandAccent,
                      borderRadius: 2,
                    }}
                  />
                ) : (
                  <div
                    style={{
                      fontFamily: fonts.mono,
                      fontSize: 22,
                      fontWeight: 700,
                      color: palette.brandAccent,
                      textShadow: "0 0 12px rgba(61, 214, 140, 0.6)",
                    }}
                  >
                    &gt; ▋
                  </div>
                )}
              </div>
            </TerminalWindow>
          </div>
        </div>

        {/* MONSTER TORSO & CHEST */}
        <div
          style={{
            position: "relative",
            zIndex: 30,
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
          }}
        >
          {/* Upper chest: Central terminal with Close Target [X] */}
          <TerminalWindow
            title="CORE_MONSTER — pid: 99401"
            status={cursorClicked ? "MULTIPLYING!" : "OVERLOADED"}
            statusColor={palette.terminalRed}
            width={480}
            height={220}
            isCloseTarget={frame >= 85 && frame < 125}
            lines={[
              { text: "[TAB CLUSTER] 872 processes running in parallel", color: palette.terminalRed },
              { text: "CPU: 394% | RAM: 15.2GB / 16.0GB", color: palette.terminalYellow },
              { text: "DO NOT CLOSE: Auto-restart active on SIGINT", color: palette.textMuted },
            ]}
          />

          {/* Lower belly: Second wide terminal */}
          <div style={{ marginTop: -40, zIndex: 25 }}>
            <TerminalWindow
              title="SUB-THREAD STACK — 14 AGENTS"
              status="OUT OF MEMORY"
              statusColor={palette.terminalYellow}
              width={540}
              height={180}
              lines={[
                { text: "agent_runner: thread pool exhausted", color: palette.terminalYellow },
                { text: "spawning 4 additional rescue workers...", color: palette.terminalRed },
              ]}
            />
          </div>
        </div>

        {/* LEFT ARM (The Spawner) */}
        <div
          style={{
            position: "absolute",
            left: -180,
            top: 140,
            transformOrigin: "top right",
            transform: `rotateZ(${leftArmAngle}deg)`,
            zIndex: 20,
          }}
        >
          <TerminalWindow
            title="SPAWNER_ARM — l.sh"
            width={240}
            height={130}
            lines={[{ text: "+ npm run dev", color: palette.text }]}
          />
          {/* Forearm */}
          <div
            style={{
              position: "absolute",
              left: -120,
              top: 80,
              transformOrigin: "top right",
              transform: `rotateZ(${leftForearmAngle}deg)`,
            }}
          >
            <TerminalWindow
              title="CLAW_L"
              width={180}
              height={100}
              lines={[{ text: "fork() -> pid: 401", color: palette.terminalYellow }]}
            />
          </div>
        </div>

        {/* RIGHT ARM (The Sweeper) */}
        <div
          style={{
            position: "absolute",
            right: -180,
            top: 140,
            transformOrigin: "top left",
            transform: `rotateZ(${rightArmAngle}deg)`,
            zIndex: 20,
          }}
        >
          <TerminalWindow
            title="CLEANER_ARM — kill -9"
            width={240}
            height={130}
            lines={[{ text: "kill -9 8832 (failed)", color: palette.terminalRed }]}
          />
          {/* Forearm */}
          <div
            style={{
              position: "absolute",
              right: -120,
              top: 80,
              transformOrigin: "top left",
              transform: `rotateZ(${rightForearmAngle}deg)`,
            }}
          >
            <TerminalWindow
              title="CLAW_R"
              width={180}
              height={100}
              lines={[{ text: "EPERM: operation not permitted", color: palette.textMuted }]}
            />
          </div>
        </div>

        {/* LEGS / BASE */}
        <div
          style={{
            display: "flex",
            gap: 40,
            marginTop: -30,
            zIndex: 10,
          }}
        >
          <TerminalWindow
            title="FOOT_L"
            width={200}
            height={90}
            lines={[{ text: "swap: 8.2GB", color: palette.textMuted }]}
          />
          <TerminalWindow
            title="FOOT_R"
            width={200}
            height={90}
            lines={[{ text: "io_wait: 94%", color: palette.textMuted }]}
          />
        </div>

        {/* SPAWNED BURST WINDOWS from frantic arm */}
        {frame >= 55 && (
          <div
            style={{
              position: "absolute",
              left: -380,
              top: 50,
              transform: `scale(${spawn1}) rotateZ(-12deg)`,
              zIndex: 50,
            }}
          >
            <TerminalWindow
              title="+ NEW AGENT 41"
              status="RUNNING"
              width={260}
              height={120}
              lines={[{ text: "Agent initialized...", color: palette.text }]}
            />
          </div>
        )}
        {frame >= 85 && (
          <div
            style={{
              position: "absolute",
              left: -440,
              top: 220,
              transform: `scale(${spawn2}) rotateZ(18deg)`,
              zIndex: 50,
            }}
          >
            <TerminalWindow
              title="+ NEW AGENT 42"
              status="WAITING"
              statusColor={palette.terminalYellow}
              width={260}
              height={120}
              lines={[{ text: "Waiting on Agent 41...", color: palette.terminalYellow }]}
            />
          </div>
        )}
        {frame >= 115 && (
          <div
            style={{
              position: "absolute",
              left: -320,
              top: 360,
              transform: `scale(${spawn3}) rotateZ(-8deg)`,
              zIndex: 50,
            }}
          >
            <TerminalWindow
              title="+ NEW AGENT 43"
              status="BLOCKED"
              statusColor={palette.terminalRed}
              width={260}
              height={120}
              lines={[{ text: "Deadlock detected", color: palette.terminalRed }]}
            />
          </div>
        )}

        {/* CLICK BURST EXTRA WINDOWS (after clicking [X]) */}
        {frame >= 105 && (
          <>
            <div
              style={{
                position: "absolute",
                right: -420,
                top: 20,
                transform: `scale(${burstProgress}) rotateZ(14deg)`,
                zIndex: 60,
              }}
            >
              <TerminalWindow
                title="RESCUE_DAEMON — SPARKED"
                status="DUPLICATE"
                statusColor={palette.terminalRed}
                width={300}
                height={150}
                lines={[
                  { text: "Close cancelled by daemon", color: palette.terminalRed },
                  { text: "Spawning backup instance...", color: palette.text },
                ]}
              />
            </div>
            <div
              style={{
                position: "absolute",
                right: -360,
                top: 240,
                transform: `scale(${burstProgress}) rotateZ(-16deg)`,
                zIndex: 60,
              }}
            >
              <TerminalWindow
                title="WATCHER_LOOP_ERROR"
                status="CRASH"
                statusColor={palette.terminalRed}
                width={280}
                height={140}
                lines={[
                  { text: "FATAL: Recursion limit 1000 reached", color: palette.terminalRed },
                ]}
              />
            </div>
          </>
        )}

        {/* TINY WHITE ARROW CURSOR */}
        {frame >= 70 && frame < 135 && (
          <div
            style={{
              position: "absolute",
              top: 155,
              left: 240,
              transform: `translate(${cursorX}px, ${cursorY}px) scale(${cursorScale})`,
              zIndex: 999,
              pointerEvents: "none",
            }}
          >
            <svg
              width="28"
              height="28"
              viewBox="0 0 24 24"
              fill="none"
              style={{
                filter: "drop-shadow(0 4px 8px rgba(0,0,0,0.8))",
              }}
            >
              <path
                d="M3 2L10 21L13.5 13.5L21 10L3 2Z"
                fill="#FFFFFF"
                stroke="#000000"
                strokeWidth="1.5"
                strokeLinejoin="round"
              />
            </svg>
          </div>
        )}
      </div>

      {/* On-screen Typography: Scene 3 copy */}
      <div
        style={{
          position: "absolute",
          top: 70,
          left: 140,
          display: "flex",
          flexDirection: "column",
          gap: 6,
          zIndex: 100,
        }}
      >
        <div
          style={{
            fontFamily: fonts.mono,
            fontSize: 13,
            fontWeight: 500,
            letterSpacing: "0.2em",
            color: palette.brandAccent,
            textTransform: "uppercase",
            opacity: textOpacity,
          }}
        >
          03 / UNMANAGED COMPLEXITY
        </div>
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 44,
            fontWeight: 700,
            letterSpacing: "-0.03em",
            color: palette.text,
            opacity: textOpacity,
          }}
        >
          NOW YOU'RE MANAGING AN ARMY OF TABS.
        </div>
      </div>

      {/* Deadpan punchline subtitle during pause */}
      {frame >= 150 && (
        <div
          style={{
            position: "absolute",
            bottom: 70,
            display: "flex",
            justifyContent: "center",
            width: "100%",
            zIndex: 100,
            opacity: punchlineOpacity,
          }}
        >
          <div
            style={{
              backgroundColor: "rgba(21, 24, 22, 0.85)",
              border: `1px solid ${palette.border}`,
              padding: "12px 28px",
              borderRadius: 8,
              backdropFilter: "blur(12px)",
              fontFamily: fonts.sans,
              fontSize: 22,
              fontWeight: 500,
              color: palette.textMuted,
              letterSpacing: "0.02em",
            }}
          >
            And somehow, you're not building software.
          </div>
        </div>
      )}
    </AbsoluteFill>
  );
};
