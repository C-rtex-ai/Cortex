// Points the global Claude Code and Antigravity status lines back at the user's real Cortex bridge
// (the state before this QA session), changing only statusLine.command.
import fs from "node:fs";
import path from "node:path";

const home = process.env.USERPROFILE;
const usage = path.join(home, "AppData", "Local", "Cortex", "usage").split(path.sep).join("/");
const targets = [
  [path.join(home, ".claude", "settings.json"), `powershell -NoProfile -ExecutionPolicy Bypass -File ${usage}/claude_statusline_bridge.ps1`],
  [path.join(home, ".gemini", "antigravity-cli", "settings.json"), `powershell -NoProfile -ExecutionPolicy Bypass -File ${usage}/antigravity_statusline_bridge.ps1`],
];
for (const [file, command] of targets) {
  const text = fs.readFileSync(file, "utf8");
  const json = JSON.parse(text);
  const before = json.statusLine?.command;
  if (!before || !before.includes("statusline_bridge.ps1")) { console.log(`${file}: not a Cortex bridge, left alone`); continue; }
  json.statusLine.command = command;
  const eol = text.includes("\r\n") ? "\r\n" : "\n";
  fs.writeFileSync(file, JSON.stringify(json, null, 2).replace(/\n/g, eol) + (text.endsWith("\n") ? eol : ""));
  const check = JSON.parse(fs.readFileSync(file, "utf8")).statusLine.command;
  console.log(`${path.basename(path.dirname(file))}/settings.json: ${check === command ? "restored" : "MISMATCH"}`);
}
