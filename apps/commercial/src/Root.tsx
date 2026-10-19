import { Composition, Folder } from "remotion";
import { Commercial } from "./Commercial";
import { Dispatch } from "./v3/Dispatch";
import { MoreAiMoreWork } from "./v4/MoreAiMoreWork";
import { OneDevWholeTeam } from "./v5/OneDevWholeTeam";
import { Reset } from "./v2/Reset";
import { CortexDontFeedTheChaos } from "./chaos/CortexDontFeedTheChaos";
import { Scene1Opening } from "./scenes/Scene1Opening";
import { Scene2Fragmentation } from "./scenes/Scene2Fragmentation";
import { Scene3BrandTurn } from "./scenes/Scene3BrandTurn";
import { Scene4Product } from "./scenes/Scene4Product";
import { Scene5Converge } from "./scenes/Scene5Converge";
import { Scene6Statement } from "./scenes/Scene6Statement";
import { Architecture } from "./architecture/Architecture";
import { Scene7Endcard } from "./scenes/Scene7Endcard";
import { CortexV15Presentation } from "./v1_5/CortexV15Presentation";
import { Scene1Evolution } from "./v1_5/scenes/Scene1Evolution";
import { Scene2Coordination } from "./v1_5/scenes/Scene2Coordination";
import { Scene3Mechanics } from "./v1_5/scenes/Scene3Mechanics";
import { Scene4ProductDemo } from "./v1_5/scenes/Scene4ProductDemo";
import { Scene5Positioning } from "./v1_5/scenes/Scene5Positioning";
import { Scene6BrandReveal } from "./v1_5/scenes/Scene6BrandReveal";
import { MoreAgentsOneDirection } from "./v6/MoreAgentsOneDirection";
import { DURATION, FPS, HEIGHT, WIDTH } from "./v6/timeline";

export const RemotionRoot: React.FC = () => {
  return (
    <>
      {/* V6 — "MORE AGENTS. ONE DIRECTION." — 30 s vertical commercial. */}
      <Composition
        id="CortexMoreAgentsOneDirection"
        component={MoreAgentsOneDirection}
        durationInFrames={DURATION}
        fps={FPS}
        width={WIDTH}
        height={HEIGHT}
      />
      <Composition
        id="CortexV15Presentation"
        component={CortexV15Presentation}
        durationInFrames={1350}
        fps={30}
        width={1080}
        height={1920}
      />
      <Composition
        id="CortexDontFeedTheChaos"
        component={CortexDontFeedTheChaos}
        durationInFrames={1050}
        fps={30}
        width={1920}
        height={1080}
      />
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
      <Composition
        id="CortexMoreWork"
        component={MoreAiMoreWork}
        durationInFrames={990}
        fps={30}
        width={1080}
        height={1920}
      />
      <Composition
        id="CortexWholeTeam"
        component={OneDevWholeTeam}
        durationInFrames={990}
        fps={30}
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
      <Folder name="V15Scenes">
        <Composition
          id="V15-Scene1-Evolution"
          component={Scene1Evolution}
          durationInFrames={210}
          fps={30}
          width={1080}
          height={1920}
        />
        <Composition
          id="V15-Scene2-Coordination"
          component={Scene2Coordination}
          durationInFrames={210}
          fps={30}
          width={1080}
          height={1920}
        />
        <Composition
          id="V15-Scene3-Mechanics"
          component={Scene3Mechanics}
          durationInFrames={360}
          fps={30}
          width={1080}
          height={1920}
        />
        <Composition
          id="V15-Scene4-ProductDemo"
          component={Scene4ProductDemo}
          durationInFrames={225}
          fps={30}
          width={1080}
          height={1920}
        />
        <Composition
          id="V15-Scene5-Positioning"
          component={Scene5Positioning}
          durationInFrames={180}
          fps={30}
          width={1080}
          height={1920}
        />
        <Composition
          id="V15-Scene6-BrandReveal"
          component={Scene6BrandReveal}
          durationInFrames={165}
          fps={30}
          width={1080}
          height={1920}
        />
      </Folder>
      <Composition
        id="ArchitectureOfOrder"
        component={Architecture}
        durationInFrames={1200}
        fps={30}
        width={1080}
        height={1920}
      />
    </>
  );
};
