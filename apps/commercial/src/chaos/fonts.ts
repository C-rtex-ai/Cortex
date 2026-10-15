import { loadFont } from "@remotion/fonts";
import { staticFile } from "remotion";

export const initFonts = () => {
  void loadFont({
    family: "Inter",
    url: staticFile("fonts/inter-400.woff2"),
    weight: "400",
  });
  void loadFont({
    family: "Inter",
    url: staticFile("fonts/inter-600.woff2"),
    weight: "600",
  });
  void loadFont({
    family: "JetBrains Mono",
    url: staticFile("fonts/jbmono-400.woff2"),
    weight: "400",
  });
  void loadFont({
    family: "JetBrains Mono",
    url: staticFile("fonts/jbmono-500.woff2"),
    weight: "500",
  });
  void loadFont({
    family: "Space Grotesk",
    url: staticFile("fonts/spacegrotesk-700.woff2"),
    weight: "700",
  });
};
