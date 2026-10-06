import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "./styles/tokens.css";
import "./styles/global.css";

import { createRoot } from "react-dom/client";

import { App } from "./App";
import { FakeCore, makeAgent } from "./test/fakeCore";

const shell = makeAgent({ display_name: "claude-1", state: "READY", interaction: "terminal" });
const plain = makeAgent({ display_name: "structured-1", state: "READY" });
const idle = makeAgent({ display_name: "idle-1", state: "STOPPED", interaction: "terminal" });
const core = new FakeCore({ agents: [shell, plain, idle] });
core.openTerminal(shell.agent_id);
const ESC = "\x1b";
core.terminalOutput(
  shell.agent_id,
  `${ESC}[1;32mClaude Code${ESC}[0m ${ESC}[2mv2.1.289${ESC}[0m\r\n` +
    `${ESC}[38;5;208m256-color${ESC}[0m ${ESC}[31mred${ESC}[0m ${ESC}[34mblue${ESC}[0m ${ESC}[7minverse${ESC}[0m\r\n` +
    `\u256d${"\u2500".repeat(30)}\u256e\r\n\u2502 box drawing and \u00e9\u00e8 \u20ac      \u2502\r\n\u2570${"\u2500".repeat(30)}\u256f\r\n` +
    `> typed prompt`,
);
setTimeout(() => core.terminalOutput(shell.agent_id, `${ESC}[2K\r${ESC}[36mlive update after 600 ms${ESC}[0m`), 600);
core.output.set(plain.agent_id, [{ seq: 0, stream: "stdout", text: "structured output line" }]);

createRoot(document.getElementById("root")!).render(<App client={core} />);

setTimeout(() => {
  const t = core.terminals.get(shell.agent_id);
  document.getElementById("dbg")!.textContent =
    `core console ${t?.cols}x${t?.rows}; resize calls ${JSON.stringify(core.callsTo("resizeTerminal").map((a) => a.slice(2)))}; reads ${core.callsTo("readTerminal").length}; max concurrent reads ${core.maxConcurrentTerminalReads}`;
  document.title = "DONE";
}, 2500);
