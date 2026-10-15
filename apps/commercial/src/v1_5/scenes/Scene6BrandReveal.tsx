import React from "react";
import { AbsoluteFill, Img, staticFile, useCurrentFrame } from "remotion";
import { palette, fonts, SAFE, ease, animate } from "../theme";

export const Scene6BrandReveal: React.FC = () => {
  const frame = useCurrentFrame();

  // Logo entrance
  const logoScale = animate(frame, 0, 35, [0.75, 1.0], ease.overshoot);
  const logoOpacity = animate(frame, 0, 25, [0, 1], ease.arrive);

  // Halo aura behind logo
  const haloScale = animate(frame, 15, 60, [0.8, 1.15], ease.smooth);
  const haloOpacity = animate(frame, 15, 50, [0, 0.4], ease.arrive);

  // Typography
  const brandOpacity = animate(frame, 20, 45, [0, 1], ease.arrive);
  const brandY = animate(frame, 20, 50, [20, 0], ease.arrive);

  const tagOpacity = animate(frame, 45, 70, [0, 1], ease.arrive);
  const tagY = animate(frame, 45, 75, [15, 0], ease.arrive);

  const subOpacity = animate(frame, 70, 95, [0, 1], ease.arrive);

  const urlOpacity = animate(frame, 90, 115, [0, 1], ease.arrive);
  const urlY = animate(frame, 90, 120, [12, 0], ease.arrive);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        display: "flex",
        flexDirection: "column",
        alignItems: "center",
        justifyContent: "center",
        overflow: "hidden",
      }}
    >
      {/* Background radial glow */}
      <div
        style={{
          position: "absolute",
          width: 750,
          height: 750,
          borderRadius: "50%",
          background: `radial-gradient(circle, rgba(49, 92, 70, ${haloOpacity}) 0%, rgba(13, 15, 14, 0) 70%)`,
          transform: `scale(${haloScale})`,
          pointerEvents: "none",
        }}
      />

      {/* Subtle coordinate crosshair grid */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          backgroundImage: `
            linear-gradient(to right, rgba(42, 46, 43, 0.15) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(42, 46, 43, 0.15) 1px, transparent 1px)
          `,
          backgroundSize: "80px 80px",
          backgroundPosition: "center center",
          maskImage: "radial-gradient(circle at 50% 50%, black 20%, transparent 75%)",
          pointerEvents: "none",
        }}
      />

      {/* Center Lockup Stack */}
      <div
        style={{
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          gap: 22,
          zIndex: 10,
          padding: `0 ${SAFE.left}px`,
        }}
      >
        {/* Real Cortex Logo */}
        <div
          style={{
            width: 130,
            height: 130,
            transform: `scale(${logoScale})`,
            opacity: logoOpacity,
            position: "relative",
          }}
        >
          <Img
            src={staticFile("img/logo.png")}
            alt="Cortex Logo"
            style={{
              width: "100%",
              height: "100%",
              objectFit: "contain",
              filter: "drop-shadow(0 12px 30px rgba(0,0,0,0.85))",
            }}
          />
        </div>

        {/* Brand Name & Version Tag */}
        <div
          style={{
            display: "flex",
            alignItems: "baseline",
            gap: 14,
            opacity: brandOpacity,
            transform: `translateY(${brandY}px)`,
          }}
        >
          <span
            style={{
              fontFamily: fonts.display,
              fontSize: 76,
              fontWeight: 700,
              color: palette.text,
              letterSpacing: "0.08em",
              textTransform: "uppercase",
            }}
          >
            CORTEX
          </span>
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 22,
              fontWeight: 700,
              color: palette.brandAccent,
              border: `1px solid ${palette.brandGreen}`,
              padding: "4px 10px",
              borderRadius: 6,
            }}
          >
            V1.5
          </span>
        </div>

        {/* Tagline */}
        <div
          style={{
            fontFamily: fonts.mono,
            fontSize: 22,
            fontWeight: 600,
            letterSpacing: "0.14em",
            color: palette.text,
            textTransform: "uppercase",
            textAlign: "center",
            opacity: tagOpacity,
            transform: `translateY(${tagY}px)`,
          }}
        >
          INTELLIGENCE,{" "}
          <span style={{ color: palette.brandAccent }}>ORCHESTRATED.</span>
        </div>

        {/* Explanatory Positioning Subtitle */}
        <div
          style={{
            fontFamily: fonts.sans,
            fontSize: 16,
            color: palette.textMuted,
            textAlign: "center",
            maxWidth: 520,
            lineHeight: 1.4,
            opacity: subOpacity,
          }}
        >
          The open orchestration layer for developer agents, CLIs, and tools.
        </div>

        {/* Website URL Pill */}
        <div
          style={{
            marginTop: 20,
            display: "flex",
            alignItems: "center",
            gap: 10,
            backgroundColor: "rgba(21, 24, 22, 0.95)",
            border: `1px solid ${palette.brandGreenLight}`,
            padding: "10px 24px",
            borderRadius: 8,
            boxShadow: "0 12px 36px rgba(0,0,0,0.7)",
            opacity: urlOpacity,
            transform: `translateY(${urlY}px)`,
          }}
        >
          <div
            style={{
              width: 8,
              height: 8,
              borderRadius: "50%",
              backgroundColor: palette.brandAccent,
              boxShadow: `0 0 10px ${palette.brandAccent}`,
            }}
          />
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 18,
              fontWeight: 500,
              color: palette.text,
              letterSpacing: "0.06em",
            }}
          >
            cortex-ai.pntr.dev
          </span>
        </div>
      </div>
    </AbsoluteFill>
  );
};
