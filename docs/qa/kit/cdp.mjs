// Minimal CDP driver for the Cortex WebView2 window (Node 24, no deps).
// Usage: node cdp.mjs <port> <command> [args...]
//   eval <js>            evaluate an expression (awaited), print JSON
//   evalfile <file>      evaluate a file's contents
//   shot <png>           screenshot
//   pages <outdir>       visit every sidebar page, record heading/errors/screenshot
//   watch <secs>         collect console errors/exceptions for N seconds
import fs from "node:fs";
import path from "node:path";

const [port, cmd, ...args] = process.argv.slice(2);
const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("no page target");
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
let id = 0;
const waiting = new Map();
const problems = [];
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id); return; }
  if (msg.method === "Runtime.exceptionThrown") problems.push({ kind: "exception", text: msg.params.exceptionDetails?.exception?.description ?? msg.params.exceptionDetails?.text });
  if (msg.method === "Runtime.consoleAPICalled" && ["error", "warning", "assert"].includes(msg.params.type))
    problems.push({ kind: `console.${msg.params.type}`, text: msg.params.args.map((a) => a.value ?? a.description ?? "").join(" ").slice(0, 400) });
  if (msg.method === "Log.entryAdded" && ["error", "warning"].includes(msg.params.entry.level))
    problems.push({ kind: `log.${msg.params.entry.level}`, text: `${msg.params.entry.text} ${msg.params.entry.url ?? ""}`.slice(0, 400) });
};
const send = (method, params = {}) => new Promise((r) => { const i = ++id; waiting.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const evalJs = async (expression) => {
  const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails.text);
  return r.result?.result?.value;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const shot = async (file) => { const r = await send("Page.captureScreenshot", { format: "png" }); fs.writeFileSync(file, Buffer.from(r.result.data, "base64")); };
await send("Runtime.enable");
await send("Log.enable");

const AREAS = {
  Workspace: ["Agents", "CLI usage", "Tasks", "Projects"],
  Chats: ["Chats"],
  Activity: ["Processes", "Events"],
  Control: ["Approvals", "Permissions"],
  Extensions: ["MCP", "Skills", "Hooks", "Behaviours"],
  Settings: ["General", "Runtimes", "Models", "Account", "Apps"],
};

async function openPage(area, label) {
  return evalJs(`(async () => {
    const nav = document.querySelector('nav[aria-label="Primary"]');
    if (!nav) return "no-nav";
    const btns = [...nav.querySelectorAll("button")];
    const group = btns.find((b) => b.textContent.trim().startsWith(${JSON.stringify(area)}));
    if (!group) return "no-group";
    if (group.getAttribute("aria-expanded") !== "true") group.click();
    await new Promise((r) => setTimeout(r, 200));
    const name = ${JSON.stringify(area + " pages")};
    const list = nav.querySelector('[role=group][aria-label="' + name + '"]') ?? document.querySelector('nav[aria-label="' + name + '"]');
    if (!list) return "single";
    const item = [...list.querySelectorAll("button,a")].find((b) => b.textContent.trim().startsWith(${JSON.stringify(label)}));
    if (!item) return "no-item";
    item.click();
    return "ok";
  })()`);
}

const pageState = () => evalJs(`(() => {
  const main = document.querySelector("main") ?? document.body;
  const h = main.querySelector("h1,h2");
  const text = main.innerText;
  return {
    heading: h?.innerText ?? null,
    current: document.querySelector('nav[aria-label="Primary"] [aria-current="page"]')?.innerText ?? null,
    chars: text.length,
    suspicious: (text.match(/\\b(undefined|NaN|null|\\[object Object\\])\\b/g) ?? []).slice(0, 5),
    alerts: [...document.querySelectorAll('[role=alert]')].map((a) => a.innerText.slice(0, 200)),
    dialogs: [...document.querySelectorAll('[role=dialog],[role=alertdialog]')].map((d) => (d.getAttribute("aria-label") ?? d.innerText).slice(0, 120)),
    buttonsNoName: [...main.querySelectorAll("button")].filter((b) => !b.innerText.trim() && !b.getAttribute("aria-label") && !b.getAttribute("title")).length,
  };
})()`);

if (cmd === "eval") console.log(JSON.stringify(await evalJs(args.join(" ")), null, 1));
else if (cmd === "evalfile") console.log(JSON.stringify(await evalJs(fs.readFileSync(args[0], "utf8")), null, 1));
else if (cmd === "shot") await shot(args[0]);
else if (cmd === "watch") { await sleep(Number(args[0]) * 1000); console.log(JSON.stringify(problems, null, 1)); }
else if (cmd === "pages") {
  const out = args[0];
  fs.mkdirSync(out, { recursive: true });
  const report = [];
  for (const [area, labels] of Object.entries(AREAS)) {
    for (const label of labels) {
      const before = problems.length;
      const t0 = Date.now();
      const nav = await openPage(area, label);
      await sleep(900);
      const st = await pageState();
      const file = path.join(out, `${area}-${label}.png`.replace(/\s+/g, "_"));
      await shot(file);
      report.push({ area, label, nav, ms: Date.now() - t0, ...st, problems: problems.slice(before) });
    }
  }
  console.log(JSON.stringify(report, null, 1));
}
ws.close();
