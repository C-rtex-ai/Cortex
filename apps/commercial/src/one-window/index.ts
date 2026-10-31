// Separate entry point so the existing src/index.ts and src/Root.tsx stay untouched.
// Render: npx remotion render src/one-window/index.ts CortexOneWindow out/<file>.mp4
import "../fonts";
import { registerRoot } from "remotion";
import { OneWindowRoot } from "./Root";

registerRoot(OneWindowRoot);
