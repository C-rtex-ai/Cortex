// Builds the `cortex` command of collaboration (crates/cortex-cli) and stages it where Tauri looks for a sidecar:
// `src-tauri/binaries/cortex-<target triple>[.exe]`. The installer then puts it beside the app as `cortex.exe`,
// which is where the Core looks for it. Only `npm run installer` runs it (through `tauri.installer.conf.json`), so a
// plain `cargo build` of the desktop never needs the staged file.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");
execFileSync("cargo", ["build", "--release", "--locked", "-p", "cortex-cli"], { cwd: root, stdio: "inherit" });

const host = /host: (\S+)/.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }));
if (!host) throw new Error("rustc -vV does not name the host target");
const extension = process.platform === "win32" ? ".exe" : "";
const target = process.env.CARGO_TARGET_DIR ?? path.join(root, "target");
const from = path.join(target, "release", `cortex${extension}`);
const to = path.join(root, "apps", "desktop", "src-tauri", "binaries", `cortex-${host[1]}${extension}`);
mkdirSync(path.dirname(to), { recursive: true });
copyFileSync(from, to);
console.log(`staged ${from} as ${to}`);
