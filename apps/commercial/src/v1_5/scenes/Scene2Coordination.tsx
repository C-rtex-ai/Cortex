import React from "react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { palette, fonts, SAFE, ease, animate } from "../theme";
import { HeaderKicker } from "../components/HeaderKicker";
import { TaskNode } from "../components/TaskNode";

export const Scene2Coordination: React.FC = () => {
  const frame = useCurrentFrame();

  // Entrance animations
  const kickerOpacity = animate(frame, 0, 20, [0, 1], ease.arrive);
  const headlineOpacity = animate(frame, 5, 25, [0, 1], ease.arrive);
  const headlineY = animate(frame, 5, 30, [25, 0], ease.arrive);

  // Objective Card drop
  const objectiveY = animate(frame, 20, 50, [-40, 0], ease.overshoot);
  const objectiveOpacity = animate(frame, 20, 40, [0, 1], ease.arrive);

  // Connection Rails draw
  const railProgress = animate(frame, 45, 95, [0, 1], ease.smooth);

  // Task Nodes entrance
  const task1Opacity = animate(frame, 55, 75, [0, 1], ease.arrive);
  const task1X = animate(frame, 55, 80, [-30, 0], ease.arrive);

  const task2Opacity = animate(frame, 75, 95, [0, 1], ease.arrive);
  const task2X = animate(frame, 75, 100, [-30, 0], ease.arrive);

  const task3Opacity = animate(frame, 95, 115, [0, 1], ease.arrive);
  const task3X = animate(frame, 95, 120, [-30, 0], ease.arrive);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        overflow: "hidden",
      }}
    >
      {/* Dynamic connected grid */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          backgroundImage: `
            linear-gradient(to right, rgba(49, 92, 70, 0.25) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(49, 92, 70, 0.25) 1px, transparent 1px)
          `,
          backgroundSize: "60px 60px",
          backgroundPosition: "center center",
          maskImage: "radial-gradient(ellipse 80% 80% at 50% 50%, black 40%, transparent 90%)",
        }}
      />

      {/* Header kicker */}
      <HeaderKicker step="02" label="COORDINATION" opacity={kickerOpacity} />

      {/* Headline */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 50,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          gap: 6,
          zIndex: 50,
          opacity: headlineOpacity,
          transform: `translateY(${headlineY}px)`,
        }}
      >
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 54,
            fontWeight: 700,
            color: palette.text,
            letterSpacing: "-0.03em",
            lineHeight: 1.05,
          }}
        >
          V1.5: ORCHESTRATE
          <br />
          <span style={{ color: palette.brandAccent }}>THE WORK.</span>
        </div>
      </div>

      {/* Central Pipeline Area */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 230,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          gap: 16,
          zIndex: 40,
        }}
      >
        {/* The Root Objective Box */}
        <div
          style={{
            transform: `translateY(${objectiveY}px)`,
            opacity: objectiveOpacity,
            backgroundColor: palette.surface,
            border: `1px solid ${palette.brandGreen}`,
            borderRadius: 8,
            padding: "16px 20px",
            boxShadow: `0 8px 24px rgba(0,0,0,0.6), 0 0 16px rgba(61, 214, 140, 0.15)`,
            display: "flex",
            justifyContent: "space-between",
            alignItems: "center",
          }}
        >
          <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
            <span
              style={{
                fontFamily: fonts.mono,
                fontSize: 11,
                color: palette.brandAccent,
                letterSpacing: "0.15em",
                fontWeight: 600,
              }}
            >
              OBJECTIVE · ACTIVE
            </span>
            <span
              style={{
                fontFamily: fonts.sans,
                fontSize: 18,
                fontWeight: 600,
                color: palette.text,
              }}
            >
              Fix flaky retry race in webhooks
            </span>
          </div>
          <div
            style={{
              fontFamily: fonts.mono,
              fontSize: 11,
              color: palette.textMuted,
              border: `1px solid ${palette.border}`,
              padding: "4px 8px",
              borderRadius: 4,
            }}
          >
            3 TASKS · DAG
          </div>
        </div>

        {/* Vertical Connecting Rail with drawing line */}
        <div
          style={{
            position: "relative",
            marginLeft: 32,
            height: 24,
            width: 2,
            backgroundColor: palette.border,
          }}
        >
          <div
            style={{
              position: "absolute",
              top: 0,
              left: 0,
              width: "100%",
              height: `${railProgress * 100}%`,
              backgroundColor: palette.brandAccent,
              boxShadow: `0 0 8px ${palette.brandAccent}`,
            }}
          />
        </div>

        {/* Task 1: Analyze */}
        <div
          style={{
            transform: `translateX(${task1X}px)`,
            opacity: task1Opacity,
          }}
        >
          <TaskNode
            id="TASK-01"
            title="Analyze retry concurrency & identify deadlock"
            assignedAgent="backend-01"
            runtime="Claude Code"
            status="COMPLETED"
            attempt="1/1"
          />
        </div>

        {/* Intermediate Rail */}
        <div
          style={{
            position: "relative",
            marginLeft: 32,
            height: 20,
            width: 2,
            backgroundColor: palette.border,
          }}
        >
          <div
            style={{
              position: "absolute",
              top: 0,
              left: 0,
              width: "100%",
              height: `${railProgress * 100}%`,
              backgroundColor: palette.brandAccent,
            }}
          />
        </div>

        {/* Task 2: Implement */}
        <div
          style={{
            transform: `translateX(${task2X}px)`,
            opacity: task2Opacity,
          }}
        >
          <TaskNode
            id="TASK-02"
            title="Implement atomic lock in billing-service"
            assignedAgent="migrator"
            runtime="Codex (per_turn)"
            status="RUNNING"
            attempt="1/2"
          />
        </div>

        {/* Intermediate Rail */}
        <div
          style={{
            position: "relative",
            marginLeft: 32,
            height: 20,
            width: 2,
            backgroundColor: palette.border,
          }}
        >
          <div
            style={{
              position: "absolute",
              top: 0,
              left: 0,
              width: "100%",
              height: `${railProgress * 100}%`,
              backgroundColor: palette.brandAccent,
            }}
          />
        </div>

        {/* Task 3: Test */}
        <div
          style={{
            transform: `translateX(${task3X}px)`,
            opacity: task3Opacity,
          }}
        >
          <TaskNode
            id="TASK-03"
            title="Execute parallel retry stress suite"
            assignedAgent="reviewer"
            runtime="OpenCode"
            status="READY"
            attempt="0/1"
          />
        </div>
      </div>

      {/* Bottom Editorial Callout */}
      <div
        style={{
          position: "absolute",
          bottom: SAFE.bottom,
          left: SAFE.left,
          right: SAFE.right,
          backgroundColor: palette.surfaceElevated,
          border: `1px solid ${palette.brandGreenLight}`,
          borderRadius: 8,
          padding: "16px 20px",
          display: "flex",
          alignItems: "center",
          gap: 14,
          opacity: animate(frame, 70, 95, [0, 1], ease.arrive),
        }}
      >
        <div
          style={{
            width: 10,
            height: 10,
            borderRadius: "50%",
            backgroundColor: palette.brandAccent,
            boxShadow: `0 0 8px ${palette.brandAccent}`,
          }}
        />
        <div
          style={{
            fontFamily: fonts.mono,
            fontSize: 13,
            color: palette.text,
            lineHeight: 1.4,
          }}
        >
          <strong style={{ color: palette.brandAccent }}>THE SHIFT:</strong> Tasks
          live in a directed dependency graph. Results pass automatically between
          runtimes with immutable execution history.
        </div>
      </div>
    </AbsoluteFill>
  );
};
