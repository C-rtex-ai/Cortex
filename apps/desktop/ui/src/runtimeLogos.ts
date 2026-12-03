import antigravityLogo from "./assets/brand/antigravity.svg";
import claudeLogo from "./assets/brand/claude.svg";
import cursorLogo from "./assets/brand/cursor.svg";
import kiloLogo from "./assets/brand/kilo.svg";
import openaiLogo from "./assets/brand/openai.svg";
import opencodeLogo from "./assets/brand/opencode.svg";

/**
 * Each CLI's logo, its vendor's own icon, by runtime id. OpenCode's is a light mark, so it follows the theme's
 * `--logo-filter` like Cortex's own logo; the others carry their own colors.
 */
export const RUNTIME_LOGOS: Record<string, { src: string; mark?: boolean }> = {
  "claude-code": { src: claudeLogo },
  codex: { src: openaiLogo },
  opencode: { src: opencodeLogo, mark: true },
  kilo: { src: kiloLogo },
  cursor: { src: cursorLogo },
  antigravity: { src: antigravityLogo },
};
