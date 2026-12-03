// Raw MCP probes against a running isolated Cortex. Usage: node mcp-probe.mjs <port> <token>
import http from "node:http";
import net from "node:net";

const [port, token] = process.argv.slice(2);
const results = [];
const rec = (name, ok, detail) => { results.push({ name, ok, detail }); };

function req({ method = "POST", path = "/mcp", headers = {}, body = "" }) {
  return new Promise((resolve) => {
    const t0 = Date.now();
    const r = http.request({ host: "127.0.0.1", port, method, path, headers: { Host: `127.0.0.1:${port}`, "Content-Type": "application/json", Accept: "application/json, text/event-stream", "Content-Length": Buffer.byteLength(body), ...headers } }, (res) => {
      let data = "";
      res.on("data", (d) => (data += d));
      res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, body: data, ms: Date.now() - t0 }));
    });
    r.on("error", (e) => resolve({ status: -1, body: String(e), ms: Date.now() - t0 }));
    r.setTimeout(15000, () => { r.destroy(new Error("timeout")); });
    if (body) r.write(body);
    r.end();
  });
}
const auth = { Authorization: `Bearer ${token}` };
const rpc = (method, params, id = 1) => JSON.stringify({ jsonrpc: "2.0", id, method, params });
let session = {};

let r = await req({ body: rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "qa", version: "0" } }) });
rec("no token -> 401", r.status === 401, `${r.status} www-auth=${r.headers?.["www-authenticate"] ?? ""}`);
r = await req({ headers: { Authorization: "Bearer wrong" }, body: rpc("initialize", {}) });
rec("wrong token -> 401", r.status === 401, `${r.status}`);
r = await req({ headers: { ...auth, Host: "evil.example" }, body: rpc("initialize", {}) });
rec("foreign Host -> refused", r.status >= 400 && r.status < 500, `${r.status} ${r.body.slice(0, 120)}`);
r = await req({ headers: { ...auth, Origin: "http://evil.example" }, body: rpc("initialize", {}) });
rec("foreign Origin -> refused", r.status >= 400 && r.status < 500, `${r.status} ${r.body.slice(0, 120)}`);
r = await req({ headers: { ...auth, Origin: "null" }, body: rpc("initialize", {}) });
rec("Origin null -> refused", r.status >= 400 && r.status < 500, `${r.status}`);

r = await req({ headers: auth, body: rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "qa", version: "0" } }) });
rec("initialize with token", r.status === 200, `${r.status} ${r.ms}ms ${r.body.slice(0, 160)}`);
if (r.headers?.["mcp-session-id"]) session = { "Mcp-Session-Id": r.headers["mcp-session-id"] };
await req({ headers: { ...auth, ...session }, body: JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }) });

r = await req({ headers: { ...auth, ...session }, body: rpc("tools/list", {}, 2) });
let tools = [];
try { tools = JSON.parse(r.body).result.tools.map((t) => t.name); } catch {}
rec("tools/list", tools.length > 0, `${r.status} ${r.ms}ms count=${tools.length}`);

r = await req({ headers: { ...auth, ...session }, body: "{not json" });
rec("malformed JSON -> parse error", /-32700/.test(r.body) || r.status === 400, `${r.status} ${r.body.slice(0, 140)}`);
r = await req({ headers: { ...auth, ...session }, body: rpc("tools/call", { name: "no_such_tool", arguments: {} }, 3) });
rec("unknown tool -> error", /error|isError/.test(r.body), `${r.status} ${r.body.slice(0, 160)}`);
r = await req({ headers: { ...auth, ...session }, body: rpc("tools/call", { name: "create_agent", arguments: { name: "" } }, 4) });
rec("create_agent invalid args -> error", /error|isError/.test(r.body), `${r.status} ${r.body.slice(0, 200)}`);
r = await req({ headers: { ...auth, ...session }, body: rpc("tools/call", { name: "list_agents", arguments: {} }, 5) });
rec("list_agents", r.status === 200 && !/"isError":true/.test(r.body), `${r.status} ${r.ms}ms ${r.body.slice(0, 160)}`);
r = await req({ headers: { ...auth, ...session }, body: rpc("bogus/method", {}, 6) });
rec("unknown JSON-RPC method -> -32601", /-32601/.test(r.body), `${r.status} ${r.body.slice(0, 140)}`);
r = await req({ method: "GET", headers: { ...auth, ...session } });
rec("GET /mcp", true, `${r.status} ${r.body.slice(0, 80)}`);
r = await req({ path: "/other", headers: auth, body: rpc("initialize", {}) });
rec("unknown path -> 404", r.status === 404, `${r.status}`);
r = await req({ headers: { ...auth, ...session }, body: rpc("x", { pad: "a".repeat(1024 * 1024 + 10) }, 7) });
rec("body > 1 MiB -> 413", r.status === 413, `${r.status} ${r.ms}ms`);
r = await req({ headers: { ...auth, ...session }, body: JSON.stringify([{ jsonrpc: "2.0", id: 8, method: "tools/list" }, { jsonrpc: "2.0", id: 9, method: "tools/list" }]) });
rec("JSON-RPC batch", true, `${r.status} ${r.body.slice(0, 120)}`);

// Slow-connection flood: hold 60 idle sockets, then time a legit request.
const idle = [];
for (let i = 0; i < 60; i++) { const s = net.connect(port, "127.0.0.1"); s.on("error", () => {}); s.write("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n"); idle.push(s); }
await new Promise((res) => setTimeout(res, 500));
r = await req({ headers: { ...auth, ...session }, body: rpc("tools/list", {}, 10) });
rec("legit request while 60 slow sockets held", r.status === 200, `${r.status} ${r.ms}ms`);
idle.forEach((s) => s.destroy());

// Burst: 50 parallel authorized list_agents.
const t0 = Date.now();
const burst = await Promise.all(Array.from({ length: 50 }, (_, i) => req({ headers: { ...auth, ...session }, body: rpc("tools/call", { name: "list_agents", arguments: {} }, 100 + i) })));
const codes = burst.reduce((m, b) => ((m[b.status] = (m[b.status] ?? 0) + 1), m), {});
rec("50 parallel list_agents", (codes[200] ?? 0) === 50, `${JSON.stringify(codes)} total=${Date.now() - t0}ms max=${Math.max(...burst.map((b) => b.ms))}ms`);

console.log(JSON.stringify({ tools, results }, null, 1));
