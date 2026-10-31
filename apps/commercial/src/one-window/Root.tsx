import { Composition } from "remotion";
import { DURATION, FPS } from "./config";
import { OneWindow } from "./OneWindow";

export const OneWindowRoot: React.FC = () => (
  <Composition
    id="CortexOneWindow"
    component={OneWindow}
    durationInFrames={DURATION}
    fps={FPS}
    width={1080}
    height={1920}
  />
);
