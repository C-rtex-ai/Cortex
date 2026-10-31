import type { CSSProperties } from "react";
import { Img } from "remotion";
import { COLORS } from "../theme";

type ScreenProps = {
  src: string;
  x: number;
  y: number;
  width: number;
  height: number;
  cropX?: number;
  cropY?: number;
  cropWidth?: number;
  cropHeight?: number;
  style?: CSSProperties;
  border?: boolean;
};

export const Screen: React.FC<ScreenProps> = ({
  src, x, y, width, height, cropX = 0, cropY = 0, cropWidth = 1, cropHeight = 1, style, border = true,
}) => {
  return (
    <div
      style={{
        position: "absolute",
        left: x,
        top: y,
        width: width * cropWidth,
        height: height * cropHeight,
        overflow: "hidden",
        border: border ? "1px solid " + COLORS.border : "none",
        backgroundColor: COLORS.surface,
        ...style,
      }}
    >
      <Img
        src={src}
        style={{
          position: "absolute",
          left: -width * cropX,
          top: -height * cropY,
          width,
          height,
          imageRendering: "crisp-edges",
        }}
      />
    </div>
  );
};

export const ScreenFrame: React.FC<{
  x: number; y: number; width: number; height: number;
  children: React.ReactNode; style?: CSSProperties; borderColor?: string;
}> = ({ x, y, width, height, children, style, borderColor }) => {
  return (
    <div
      style={{
        position: "absolute",
        left: x, top: y, width, height,
        border: "1px solid " + (borderColor ?? COLORS.border),
        backgroundColor: COLORS.surface,
        overflow: "hidden",
        ...style,
      }}
    >
      {children}
    </div>
  );
};