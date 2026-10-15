import React from "react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { palette, fonts, ease, animate } from "../theme";
import { TerminalWindow } from "../components/TerminalWindow";

export const Scene2Multiplication: React.FC = () => {
  const frame = useCurrentFrame();

  // Overall camera zoom-out as windows proliferate
  const cameraScale = animate(frame, 0, 180, [1.0, 0.78], ease.smooth);
  const cameraRotateZ = animate(frame, 50, 190, [0, -3.5], ease.smooth);
  const cameraRotateX = animate(frame, 60, 190, [0, 8], ease.smooth);

  // Window 1 (Base - Agent 01): Shifts left to make room
  const w1X = animate(frame, 5, 30, [0, -260], ease.overshoot);
  const w1Y = animate(frame, 5, 30, [0, -40], ease.arrive);
  const w1Rot = animate(frame, 20, 50, [0, -4], ease.smooth);

  // Window 2 (Agent 02 / WAITING): Drops from top
  const w2Enter = animate(frame, 15, 42, [-600, 40], ease.overshoot);
  const w2Opacity = animate(frame, 15, 25, [0, 1], ease.snap);
  const w2Rot = animate(frame, 30, 70, [0, 3], ease.smooth);

  // Window 3 (Agent 03 / NEEDS INPUT): Pops out to the right
  const w3Enter = animate(frame, 40, 68, [0.0, 1.0], ease.overshoot);
  const w3X = animate(frame, 40, 70, [100, 320], ease.overshoot);
  const w3Y = animate(frame, 40, 70, [-100, -80], ease.overshoot);
  const w3Rot = animate(frame, 50, 80, [10, -5], ease.smooth);

  // Window 4 (Agent 04 / STILL WORKING): Shoves in from bottom-left
  const w4Enter = animate(frame, 70, 95, [0.0, 1.0], ease.overshoot);
  const w4X = animate(frame, 70, 95, [-500, -180], ease.overshoot);
  const w4Y = animate(frame, 70, 95, [400, 160], ease.overshoot);
  const w4Rot = animate(frame, 75, 110, [-12, -7], ease.smooth);

  // Window 5 (Agent 05 / RETRYING #3): Stacks top right
  const w5Enter = animate(frame, 95, 120, [0.0, 1.0], ease.overshoot);
  const w5X = animate(frame, 95, 120, [450, 260], ease.arrive);
  const w5Y = animate(frame, 95, 120, [-400, 120], ease.arrive);
  const w5Rot = animate(frame, 100, 130, [15, 6], ease.smooth);

  // Window 6 (Subagent 06 / MERGE CONFLICT): Collides from center
  const w6Enter = animate(frame, 115, 140, [0.0, 1.0], ease.overshoot);
  const w6X = animate(frame, 115, 140, [0, -60], ease.arrive);
  const w6Y = animate(frame, 115, 140, [300, 60], ease.arrive);
  const w6Rot = animate(frame, 120, 150, [-8, 2], ease.smooth);

  // Window 7 (Agent 07 / BACKGROUND PROCESS): Cascades on top
  const w7Enter = animate(frame, 135, 155, [0.0, 1.0], ease.overshoot);
  const w7X = animate(frame, 135, 155, [-350, -400], ease.arrive);
  const w7Y = animate(frame, 135, 155, [-250, -180], ease.arrive);

  // Window 8 (Agent 08 / TIMEOUT): Final pileup
  const w8Enter = animate(frame, 150, 170, [0.0, 1.0], ease.overshoot);
  const w8X = animate(frame, 150, 170, [400, 440], ease.arrive);
  const w8Y = animate(frame, 150, 170, [150, -30], ease.arrive);
  const w8Rot = animate(frame, 150, 175, [-5, 12], ease.smooth);

  // On-screen typography
  const textOpacity = animate(frame, 10, 30, [0, 1], ease.arrive);
  const textY = animate(frame, 10, 40, [20, 0], ease.arrive);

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
      {/* Dynamic digital universe grid lines */}
      <div
        style={{
          position: "absolute",
          inset: -200,
          backgroundImage: `
            linear-gradient(to right, rgba(42, 46, 43, 0.25) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(42, 46, 43, 0.25) 1px, transparent 1px)
          `,
          backgroundSize: "80px 80px",
          transform: `scale(${cameraScale}) rotate(${cameraRotateZ}deg)`,
          maskImage: "radial-gradient(ellipse 80% 80% at 50% 50%, black 40%, transparent 85%)",
          pointerEvents: "none",
        }}
      />

      {/* Camera 2.5D container */}
      <div
        style={{
          width: 1920,
          height: 1080,
          position: "relative",
          display: "flex",
          alignItems: "center",
          justifyContent: "center",
          transformStyle: "preserve-3d",
          transform: `
            scale(${cameraScale})
            rotateX(${cameraRotateX}deg)
            rotateZ(${cameraRotateZ}deg)
          `,
        }}
      >
        {/* WINDOW 1: AGENT 01 / RUNNING */}
        <div
          style={{
            position: "absolute",
            transformStyle: "preserve-3d",
            transform: `translate3d(${w1X}px, ${w1Y}px, 0px) rotateZ(${w1Rot}deg)`,
            zIndex: 10,
          }}
        >
          <TerminalWindow
            title="AGENT 01 — zsh · worker"
            status="RUNNING"
            statusColor={palette.terminalGreen}
            width={540}
            height={290}
            lines={[
              { text: "[claude-code] Analyzing repository architecture...", color: palette.textMuted },
              { text: "Found 124 typescript source files", color: palette.text },
              { text: "Spawning AST indexer daemon [pid: 88421]", color: palette.brandAccent },
              { text: "INDEXING 42% [====>          ]", color: palette.terminalYellow },
            ]}
          />
        </div>

        {/* WINDOW 2: AGENT 02 / WAITING */}
        {frame >= 15 && (
          <div
            style={{
              position: "absolute",
              transformStyle: "preserve-3d",
              transform: `translate3d(120px, ${w2Enter}px, 30px) rotateZ(${w2Rot}deg)`,
              opacity: w2Opacity,
              zIndex: 20,
            }}
          >
            <TerminalWindow
              title="AGENT 02 — test-runner"
              status="WAITING"
              statusColor={palette.terminalYellow}
              width={520}
              height={270}
              lines={[
                { text: "[test-runner] Waiting for lock on /tmp/db...", color: palette.terminalYellow },
                { text: "Thread blocked on port :5432", color: palette.terminalRed },
                { text: "Retrying in 500ms... (attempt 3/10)", color: palette.textMuted },
              ]}
            />
          </div>
        )}

        {/* WINDOW 3: AGENT 03 / NEEDS INPUT */}
        {frame >= 40 && (
          <div
            style={{
              position: "absolute",
              transformStyle: "preserve-3d",
              transform: `translate3d(${w3X}px, ${w3Y}px, 60px) rotateZ(${w3Rot}deg) scale(${w3Enter})`,
              zIndex: 30,
            }}
          >
            <TerminalWindow
              title="AGENT 03 — code-review"
              status="NEEDS INPUT"
              statusColor={palette.terminalRed}
              width={500}
              height={260}
              lines={[
                { text: "Warning: Uncommitted changes detected in auth.ts", color: palette.terminalRed },
                { text: "Do you want to overwrite? (y/n/abort): ", color: palette.text, isPrompt: true },
                { text: "Waiting for user input... [IDLE 4m]", color: palette.terminalYellow },
              ]}
            />
          </div>
        )}

        {/* WINDOW 4: AGENT 04 / STILL WORKING */}
        {frame >= 70 && (
          <div
            style={{
              position: "absolute",
              transformStyle: "preserve-3d",
              transform: `translate3d(${w4X}px, ${w4Y}px, 80px) rotateZ(${w4Rot}deg) scale(${w4Enter})`,
              zIndex: 40,
            }}
          >
            <TerminalWindow
              title="AGENT 04 — migrator"
              status="STILL WORKING"
              statusColor={palette.terminalCyan}
              width={480}
              height={250}
              lines={[
                { text: "Migrating schema: 14/19 tables complete", color: palette.textMuted },
                { text: "Locking table `users` for exclusive write...", color: palette.text },
                { text: "Progress: [==========>   ] 74%", color: palette.terminalCyan },
              ]}
            />
          </div>
        )}

        {/* WINDOW 5: AGENT 05 / RETRYING */}
        {frame >= 95 && (
          <div
            style={{
              position: "absolute",
              transformStyle: "preserve-3d",
              transform: `translate3d(${w5X}px, ${w5Y}px, 90px) rotateZ(${w5Rot}deg) scale(${w5Enter})`,
              zIndex: 50,
            }}
          >
            <TerminalWindow
              title="AGENT 05 — docker-build"
              status="RETRYING #3"
              statusColor={palette.terminalYellow}
              width={460}
              height={230}
              lines={[
                { text: "Sending build context to Docker daemon 42MB", color: palette.textMuted },
                { text: "Step 4/12: RUN cargo build --release", color: palette.text },
                { text: "Compiler error: lifetime mismatch", color: palette.terminalRed },
              ]}
            />
          </div>
        )}

        {/* WINDOW 6: SUBAGENT 06 / MERGE CONFLICT */}
        {frame >= 115 && (
          <div
            style={{
              position: "absolute",
              transformStyle: "preserve-3d",
              transform: `translate3d(${w6X}px, ${w6Y}px, 110px) rotateZ(${w6Rot}deg) scale(${w6Enter})`,
              zIndex: 60,
            }}
          >
            <TerminalWindow
              title="GIT SYNC — merge-conflict"
              status="CONFLICT"
              statusColor={palette.terminalRed}
              width={480}
              height={220}
              lines={[
                { text: "CONFLICT (content): Merge conflict in src/core.ts", color: palette.terminalRed },
                { text: "Automatic merge failed; fix conflicts and commit.", color: palette.textMuted },
              ]}
            />
          </div>
        )}

        {/* WINDOW 7: AGENT 07 / PROCESS */}
        {frame >= 135 && (
          <div
            style={{
              position: "absolute",
              transformStyle: "preserve-3d",
              transform: `translate3d(${w7X}px, ${w7Y}px, 120px) rotateZ(-11deg) scale(${w7Enter})`,
              zIndex: 70,
            }}
          >
            <TerminalWindow
              title="LINTER — eslint daemon"
              status="BUSY"
              statusColor={palette.terminalBlue}
              width={440}
              height={200}
              lines={[
                { text: "348 errors found in 28 files", color: palette.terminalRed },
                { text: "Memory usage: 1.8GB / 2.0GB (90%)", color: palette.terminalYellow },
              ]}
            />
          </div>
        )}

        {/* WINDOW 8: AGENT 08 / TIMEOUT */}
        {frame >= 150 && (
          <div
            style={{
              position: "absolute",
              transformStyle: "preserve-3d",
              transform: `translate3d(${w8X}px, ${w8Y}px, 130px) rotateZ(${w8Rot}deg) scale(${w8Enter})`,
              zIndex: 80,
            }}
          >
            <TerminalWindow
              title="AGENT 08 — background"
              status="CRASH LOOP"
              statusColor={palette.terminalRed}
              width={420}
              height={190}
              lines={[
                { text: "Process exited with code 137 (OOMKilled)", color: palette.terminalRed },
                { text: "Restarting in 2s...", color: palette.textMuted },
              ]}
            />
          </div>
        )}
      </div>

      {/* On-screen Typography */}
      <div
        style={{
          position: "absolute",
          top: 80,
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
          02 / MULTIPLICATION
        </div>
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 48,
            fontWeight: 700,
            letterSpacing: "-0.03em",
            color: palette.text,
            opacity: textOpacity,
            transform: `translateY(${textY}px)`,
          }}
        >
          THEN ONE AGENT. THEN ANOTHER.
        </div>
      </div>
    </AbsoluteFill>
  );
};
