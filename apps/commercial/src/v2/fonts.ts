import { loadFont } from "@remotion/fonts";
import { staticFile } from "remotion";

// V2 editorial type system. OFL-licensed, self-hosted in public/fonts.
void loadFont({
  family: "Archivo Black",
  url: staticFile("fonts/archivo-black-400.woff2"),
  weight: "400",
});
void loadFont({
  family: "Space Grotesk",
  url: staticFile("fonts/spacegrotesk-700.woff2"),
  weight: "700",
});
