import React from "react";
import { AbsoluteFill, Img, staticFile, useCurrentFrame } from "remotion";
import { palette, fonts, ease, animate } from "../theme";

export const Scene5BrandReveal: React.FC = () => {
  const frame = useCurrentFrame();

  // 1. Logo emergence (frames 0 - 45)
  const logoScale = animate(frame, 0, 40, [0.65, 1.0], ease.overshoot);
  const logoOpacity = animate(frame, 0, 30, [0, 1], ease.arrive);

  // 2. Forest green halo breathing behind mark
  const haloScale = animate(frame, 15, 80, [0.8, 1.2], ease.smooth);
  const haloOpacity = animate(frame, 15, 60, [0, 0.45], ease.arrive);

  // 3. Wordmark CORTEX (frames 25 - 60)
  const brandOpacity = animate(frame, 25, 55, [0, 1], ease.arrive);
  const brandY = animate(frame, 25, 60, [20, 0], ease.arrive);
  const brandTracking = animate(frame, 25, 70, [0.25, 0.12], ease.arrive);

  // 4. Punchline Tagline (frames 55 - 90)
  const tagOpacity = animate(frame, 55, 85, [0, 1], ease.arrive);
  const tagY = animate(frame, 55, 90, [15, 0], ease.arrive);

  // 5. Positioning Badge "NOT ANOTHER AI." (frames 85 - 120)
  const badgeOpacity = animate(frame, 85, 115, [0, 1], ease.arrive);

  // 6. Website URL (frames 110 - 145)
  const urlOpacity = animate(frame, 110, 140, [0, 1], ease.arrive);
  const urlY = animate(frame, 110, 145, [12, 0], ease.arrive);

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
          width: 700,
          height: 700,
          borderRadius: "50%",
          background: `radial-gradient(circle, rgba(49, 92, 70, ${haloOpacity}) 0%, rgba(13, 15, 14, 0) 70%)`,
          transform: `scale(${haloScale})`,
          pointerEvents: "none",
        }}
      />

      {/* Subtle coordinate crosshair markers */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          backgroundImage: `
            linear-gradient(to right, rgba(42, 46, 43, 0.15) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(42, 46, 43, 0.15) 1px, transparent 1px)
          `,
          backgroundSize: "120px 120px",
          backgroundPosition: "center center",
          maskImage: "radial-gradient(circle at 50% 50%, black 20%, transparent 75%)",
          pointerEvents: "none",
        }}
      />

      {/* Central Lockup Container */}
      <div
        style={{
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          zIndex: 10,
          gap: 20,
        }}
      >
        {/* Authentic Cortex Logo Image */}
        <div
          style={{
            position: "relative",
            width: 110,
            height: 110,
            transform: `scale(${logoScale})`,
            opacity: logoOpacity,
          }}
        >
          <Img
            src={staticFile("img/logo.png")}
            alt="Cortex Logo"
            style={{
              width: "100%",
              height: "100%",
              objectFit: "contain",
              filter: "drop-shadow(0 10px 25px rgba(0,0,0,0.8))",
            }}
          />
        </div>

        {/* Brand Wordmark: CORTEX */}
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 64,
            fontWeight: 700,
            color: palette.text,
            letterSpacing: `${brandTracking}em`,
            opacity: brandOpacity,
            transform: `translateY(${brandY}px)`,
            textTransform: "uppercase",
            marginTop: 4,
          }}
        >
          CORTEX
        </div>

        {/* Tagline: DON'T FEED THE CHAOS. ORCHESTRATE IT. */}
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 12,
            opacity: tagOpacity,
            transform: `translateY(${tagY}px)`,
          }}
        >
          <div
            style={{
              width: 30,
              height: 1,
              backgroundColor: palette.brandAccent,
            }}
          />
          <div
            style={{
              fontFamily: fonts.mono,
              fontSize: 18,
              fontWeight: 600,
              letterSpacing: "0.14em",
              color: palette.text,
              textTransform: "uppercase",
            }}
          >
            DON'T FEED THE CHAOS.{" "}
            <span style={{ color: palette.brandAccent }}>ORCHESTRATE IT.</span>
          </div>
          <div
            style={{
              width: 30,
              height: 1,
              backgroundColor: palette.brandAccent,
            }}
          />
        </div>

        {/* Positioning Badge: NOT ANOTHER AI. */}
        <div
          style={{
            marginTop: 6,
            opacity: badgeOpacity,
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            gap: 8,
          }}
        >
          <div
            style={{
              backgroundColor: palette.surfaceElevated,
              border: `1px solid ${palette.border}`,
              padding: "6px 16px",
              borderRadius: 20,
              fontFamily: fonts.mono,
              fontSize: 12,
              fontWeight: 600,
              letterSpacing: "0.12em",
              color: palette.textMuted,
            }}
          >
            NOT ANOTHER AI
          </div>
          <div
            style={{
              fontFamily: fonts.sans,
              fontSize: 14,
              color: palette.textSubtle,
              letterSpacing: "0.04em",
            }}
          >
            Bring order to your coding agents, CLIs, and tools.
          </div>
        </div>

        {/* URL Pill */}
        <div
          style={{
            marginTop: 18,
            display: "flex",
            alignItems: "center",
            gap: 9,
            backgroundColor: "rgba(21, 24, 22, 0.9)",
            border: `1px solid ${palette.brandGreen}`,
            padding: "8px 22px",
            borderRadius: 6,
            boxShadow: "0 10px 30px rgba(0,0,0,0.6)",
            opacity: urlOpacity,
            transform: `translateY(${urlY}px)`,
          }}
        >
          <div
            style={{
              width: 7,
              height: 7,
              borderRadius: "50%",
              backgroundColor: palette.brandAccent,
              boxShadow: `0 0 8px ${palette.brandAccent}`,
            }}
          />
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 16,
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
