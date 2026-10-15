import React from "react";
import { AbsoluteFill, useCurrentFrame, useVideoConfig } from "remotion";
import { palette, fonts, ease, animate } from "../theme";
import { TerminalWindow } from "../components/TerminalWindow";

export const Scene1Opening: React.FC = () => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();

  // 1. Initial cursor blink before terminal opens (frames 0 - 35)
  const cursorOpacity = frame < 40 ? (Math.floor(frame / 6) % 2 === 0 ? 1 : 0.1) : 0;
  
  // 2. Terminal entrance (frames 30 - 65)
  // Starts collapsed at zero scale, snaps open with mechanical spring
  const scale = animate(frame, 30, 60, [0.0, 1.0], ease.overshoot);
  const opacity = animate(frame, 28, 45, [0, 1], ease.snap);
  
  // 3. Subtle floating drift
  const translateY = Math.sin((frame / fps) * 1.5) * 6;
  const rotateX = Math.cos((frame / fps) * 1.2) * 2;
  const rotateY = Math.sin((frame / fps) * 1.0) * 2.5;

  // 4. Keystroke typing animation inside terminal (frames 55 - 105)
  const commandText = "git commit -m 'one little task'";
  const typingStart = 55;
  const charsTyped = Math.floor(
    animate(frame, typingStart, 100, [0, commandText.length], ease.smooth)
  );
  const typedString = commandText.slice(0, charsTyped);
  const activeCursor = Math.floor(frame / 7) % 2 === 0;

  // 5. On-screen minimalist typography: "ONE TASK."
  // Kicker appears first, headline slides up cleanly
  const kickerOpacity = animate(frame, 45, 65, [0, 1], ease.arrive);
  const titleOpacity = animate(frame, 52, 75, [0, 1], ease.arrive);
  const titleY = animate(frame, 52, 80, [24, 0], ease.arrive);

  // Output response appearing after commit
  const showResponse = frame >= 105;

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        perspective: 1200,
        overflow: "hidden",
      }}
    >
      {/* Subtle digital universe grid lines */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          backgroundImage: `
            linear-gradient(to right, rgba(42, 46, 43, 0.25) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(42, 46, 43, 0.25) 1px, transparent 1px)
          `,
          backgroundSize: "80px 80px",
          backgroundPosition: "center center",
          opacity: animate(frame, 20, 70, [0, 0.35], ease.arrive),
          maskImage: "radial-gradient(ellipse 70% 70% at 50% 50%, black 30%, transparent 80%)",
        }}
      />

      {/* Floating initial cursor in void before spawn */}
      {frame < 35 && (
        <div
          style={{
            position: "absolute",
            width: 12,
            height: 22,
            backgroundColor: palette.text,
            opacity: cursorOpacity,
            borderRadius: 2,
            boxShadow: "0 0 16px rgba(255, 255, 255, 0.6)",
          }}
        />
      )}

      {/* Main Terminal Window */}
      {frame >= 28 && (
        <div
          style={{
            transformStyle: "preserve-3d",
            transform: `
              translateY(${translateY}px)
              rotateX(${rotateX}deg)
              rotateY(${rotateY}deg)
              scale(${scale})
            `,
            opacity,
            zIndex: 10,
          }}
        >
          <TerminalWindow
            title="bash — 80×24 · task-01"
            status="ACTIVE"
            statusColor={palette.terminalGreen}
            width={640}
            height={340}
            activeLine={typedString}
            showCursor={activeCursor}
            lines={[
              { text: "Workspace initialized: cortex-dev/local", color: palette.textMuted },
              ...(showResponse
                ? [
                    {
                      text: "[master 4a8f9c1] one little task (1 file changed, 4 insertions(+))",
                      color: palette.terminalGreen,
                    },
                    {
                      text: "READY: Waiting for next instruction...",
                      color: palette.textMuted,
                    },
                  ]
                : []),
            ]}
          />
        </div>
      )}

      {/* On-screen Typography: ONE TASK */}
      <div
        style={{
          position: "absolute",
          bottom: 110,
          left: 140,
          display: "flex",
          flexDirection: "column",
          gap: 6,
          zIndex: 20,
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
            opacity: kickerOpacity,
          }}
        >
          01 / INCEPTION
        </div>
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 54,
            fontWeight: 700,
            letterSpacing: "-0.03em",
            color: palette.text,
            opacity: titleOpacity,
            transform: `translateY(${titleY}px)`,
          }}
        >
          ONE TASK.
        </div>
      </div>
    </AbsoluteFill>
  );
};
