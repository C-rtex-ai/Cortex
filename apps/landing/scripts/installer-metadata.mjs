// Facts of a built Cortex installer for publishing it to the beta (ADR 0015): its file name, version, size and
// SHA-256, the path to upload it to in the private bucket beta-installers, and the SQL that records it.
//
//   npm run installer:metadata -- ../../target/release/bundle/nsis/Cortex_0.2.0_x64-setup.exe
//
// Prints JSON on stdout. Nothing is uploaded or changed: upload the file at `object` in the Supabase dashboard, then
// run `sql` (the database checks that the object exists and takes its size from storage).

import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { open, stat } from "node:fs/promises";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";

const FILE_NAME = /^Cortex_(\d+\.\d+\.\d+)_x64-setup\.exe$/;
/** file_size_limit of the bucket. */
const MAX_BYTES = 209_715_200;
const PROGRAM = "cortex-beta";

/** Throws with a message for people when `path` is not a Cortex installer. */
export async function installerMetadata(path) {
  const fileName = basename(path);
  const match = FILE_NAME.exec(fileName);
  if (!match) throw new Error(`${fileName} is not named Cortex_<version>_x64-setup.exe`);
  const info = await stat(path);
  if (!info.isFile()) throw new Error(`${path} is not a file`);
  if (info.size < 2 || info.size > MAX_BYTES) throw new Error(`${fileName} is ${info.size} bytes; the bucket takes 1 to ${MAX_BYTES}`);
  const handle = await open(path, "r");
  try {
    const { buffer } = await handle.read(Buffer.alloc(2), 0, 2, 0);
    if (buffer.toString("latin1") !== "MZ") throw new Error(`${fileName} is not a Windows executable (no MZ header)`);
  } finally {
    await handle.close();
  }
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  const version = match[1];
  const sha256 = hash.digest("hex");
  const object = `windows/x64/${version}/${fileName}`;
  return {
    file_name: fileName,
    version,
    size_bytes: info.size,
    sha256,
    object,
    sql: `select public.beta_publish_installer('${PROGRAM}', '${object}', '${version}', '${sha256}');`,
  };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const path = process.argv[2];
  if (!path) {
    console.error("Usage: node scripts/installer-metadata.mjs <path to Cortex_<version>_x64-setup.exe>");
    process.exit(2);
  }
  try {
    console.log(JSON.stringify(await installerMetadata(path), null, 2));
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}
