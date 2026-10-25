import { Composition } from "remotion";
import { RootBeta } from "./RootBeta";

export const RemotionRoot = () => {
  return (
    <>
      <Composition
        id="BetaAd"
        component={RootBeta}
        durationInFrames={900}
        fps={30}
        width={1080}
        height={1920}
        defaultProps={}
      />
    </>
  );
};