import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";

import { installerMetadata } from "./installer-metadata.mjs";

describe("installer metadata", () => {
  let dir;
  before(async () => {
    dir = await mkdtemp(join(tmpdir(), "cortex-installer-"));
  });
  after(async () => {
    await rm(dir, { recursive: true, force: true });
  });

  it("describes a Cortex installer and prints the SQL that records it", async () => {
    const bytes = Buffer.concat([Buffer.from("MZ"), Buffer.alloc(1000, 7)]);
    const path = join(dir, "Cortex_0.2.0_x64-setup.exe");
    await writeFile(path, bytes);

    const facts = await installerMetadata(path);
    const sha256 = createHash("sha256").update(bytes).digest("hex");
    assert.deepEqual(facts, {
      file_name: "Cortex_0.2.0_x64-setup.exe",
      version: "0.2.0",
      size_bytes: 1002,
      sha256,
      object: "windows/x64/0.2.0/Cortex_0.2.0_x64-setup.exe",
      sql: `select public.beta_publish_installer('cortex-beta', 'windows/x64/0.2.0/Cortex_0.2.0_x64-setup.exe', '0.2.0', '${sha256}');`,
    });
  });

  it("refuses a file with another name", async () => {
    const path = join(dir, "setup.exe");
    await writeFile(path, "MZ....");
    await assert.rejects(installerMetadata(path), /Cortex_<version>_x64-setup\.exe/);
  });

  it("refuses a file that is not an executable", async () => {
    const path = join(dir, "Cortex_0.2.1_x64-setup.exe");
    await writeFile(path, "<html>not an installer</html>");
    await assert.rejects(installerMetadata(path), /no MZ header/);
  });

  it("refuses a missing file", async () => {
    await assert.rejects(installerMetadata(join(dir, "Cortex_9.9.9_x64-setup.exe")), /ENOENT/);
  });
});
