import { Composition, Folder } from "remotion";
import { Commercial } from "./Commercial";
import { Dispatch } from "./v3/Dispatch";
import { Reset } from "./v2/Reset";
import { Scene1Opening } from "./scenes/Scene1Opening";
import { Scene2Fragmentation } from "./scenes/Scene2Fragmentation";
import { Scene3BrandTurn } from "./scenes/Scene3BrandTurn";
import { Scene4Product } from "./scenes/Scene4Product";
import { Scene5Converge } from "./scenes/Scene5Converge";
import { Scene6Statement } from "./scenes/Scene6Statement";
import { Scene7Endcard } from "./scenes/Scene7Endcard";

export const RemotionRoot: React.FC = () => {
  return (
    <>
      <Composition
        id="CortexCommercial"
        component={Commercial}
        durationInFrames={900}
        fps={30}
        width={1920}
        height={1080}
      />
      <Composition
        id="CortexReset"
        component={Reset}
        durationInFrames={900}
        fps={30}
        width={1080}
        height={1920}
      />
      <Composition
        id="CortexDispatch"
        component={Dispatch}
        durationInFrames={900}
        fps={60}
        width={1080}
        height={1920}
      />
      <Folder name="Scenes">
        <Composition
          id="S1Opening"
          component={Scene1Opening}
          durationInFrames={105}
          fps={30}
          width={1920}
          height={1080}
        />
        <Composition
          id="S2Fragmentation"
          component={Scene2Fragmentation}
          durationInFrames={105}
          fps={30}
          width={1920}
          height={1080}
        />
        <Composition
          id="S3BrandTurn"
          component={Scene3BrandTurn}
          durationInFrames={120}
          fps={30}
          width={1920}
          height={1080}
        />
        <Composition
          id="S4Product"
          component={Scene4Product}
          durationInFrames={180}
          fps={30}
          width={1920}
          height={1080}
        />
        <Composition
          id="S5Converge"
          component={Scene5Converge}
          durationInFrames={150}
          fps={30}
          width={1920}
          height={1080}
        />
        <Composition
          id="S6Statement"
          component={Scene6Statement}
          durationInFrames={135}
          fps={30}
          width={1920}
          height={1080}
        />
        <Composition
          id="S7Endcard"
          component={Scene7Endcard}
          durationInFrames={105}
          fps={30}
          width={1920}
          height={1080}
        />
      </Folder>
    </>
  );
};
