import { AbsoluteFill, Img, staticFile, useCurrentFrame } from "remotion";
import { MARGIN, hairline, kicker, palette, vfonts } from "../theme";

// R5 · THE PRODUCT (0-180f)
// Genuine Cortex UI (public/img/screen-agents.png) in three hard-cut,
// left-anchored editorial crops with mono callouts. No centered reveal,
// no push-in, no floating panel.
const cropBox: React.CSSProperties = {
  position: "absolute",
  left: MARGIN,
  top: 560,
  width: 952,
  height: 700,
  overflow: "hidden",
  border: `1px solid ${palette.border}`,
  backgroundColor: palette.surface,
  boxSizing: "border-box",
};

const Callout: React.FC<{ index: string; title: string; sub: string }> = ({
  index,
  title,
  sub,
}) => (
  <div style={{ position: "absolute", left: MARGIN, top: 300 }}>
    <div
      style={{
        fontFamily: vfonts.mono,
        fontSize: 26,
        letterSpacing: "0.2em",
        color: palette.healthy,
        marginBottom: 18,
      }}
    >
      ● {index}
    </div>
    <div
      style={{
        fontFamily: vfonts.grotesk,
        fontWeight: 700,
        fontSize: 68,
        lineHeight: 1.05,
        color: palette.text,
      }}
    >
      {title}
    </div>
    <div
      style={{
        fontFamily: vfonts.mono,
        fontSize: 27,
        color: palette.textSecondary,
        marginTop: 16,
      }}
    >
      {sub}
    </div>
  </div>
);

export const R5Product: React.FC = () => {
  const frame = useCurrentFrame();
  const cut = frame < 60 ? 0 : frame < 120 ? 1 : 2;

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: MARGIN, top: 148 }}>
        <div style={kicker}>CORTEX — ACTUAL PRODUCT UI</div>
      </div>
      <div style={{ ...hairline, position: "absolute", left: MARGIN, top: 210, width: 952 }} />

      {cut === 0 && (
        <>
          <Callout index="01 / STATE" title="Every agent. One screen." sub="status · output · context, live" />
          <div style={cropBox}>
            <Img
              src={staticFile("img/screen-agents.png")}
              style={{
                width: "100%",
                height: "100%",
                objectFit: "cover",
                objectPosition: "0% 0%",
                scale: "1.7",
                display: "block",
              }}
            />
          </div>
        </>
      )}
      {cut === 1 && (
        <>
          <Callout index="02 / INSTRUCT" title="Instruct → execute." sub="send an instruction. watch it run." />
          <div style={cropBox}>
            <Img
              src={staticFile("img/screen-agents.png")}
              style={{
                width: "100%",
                height: "100%",
                objectFit: "cover",
                objectPosition: "100% 30%",
                scale: "1.7",
                display: "block",
              }}
            />
          </div>
        </>
      )}
      {cut === 2 && (
        <>
          <Callout index="03 / CONTROL" title="The layer between you and the work." sub="start · stop · restart · instruct" />
          <div style={cropBox}>
            <Img
              src={staticFile("img/screen-agents.png")}
              style={{
                width: "100%",
                height: "100%",
                objectFit: "cover",
                objectPosition: "50% 100%",
                scale: "1.25",
                display: "block",
              }}
            />
          </div>
        </>
      )}

      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: 1330,
          display: "flex",
          gap: 18,
        }}
      >
        {[0, 1, 2].map((i) => (
          <div
            key={i}
            style={{
              width: 120,
              height: 6,
              backgroundColor: i === cut ? palette.healthy : palette.border,
            }}
          />
        ))}
      </div>
    </AbsoluteFill>
  );
};
