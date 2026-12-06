// Regenerates src-tauri/icons from assets/icon.svg. App icon sizes of 32 px
// and below use assets/icon-small.svg (one bold ring), as in the brand sheet's
// app icon, since the full rings blur at that size inside the icon's frame.
// Run: node scripts/icons.mjs
import { execSync } from "node:child_process";
import {
  mkdtempSync,
  readFileSync,
  writeFileSync,
  copyFileSync,
  rmSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const out = join(root, "src-tauri/icons");
const tmp = mkdtempSync(join(tmpdir(), "pulse-icons-"));
const icon = (src, dir) =>
  execSync(`npx tauri icon "${join(root, src)}" -o "${dir}"`, {
    cwd: root,
    stdio: "ignore",
  });
try {
  icon("assets/icon.svg", out);
  icon("assets/icon-small.svg", tmp);

  // Desktop app only: no mobile icons.
  for (const p of ["android", "ios", "64x64.png"])
    rmSync(join(out, p), { recursive: true, force: true });
  for (const p of ["32x32.png", "Square30x30Logo.png"])
    copyFileSync(join(tmp, p), join(out, p));

  // .ico: entries of 32 px and below from the small icon, the rest from the full one.
  const entries = (buf) =>
    Array.from({ length: buf.readUInt16LE(4) }, (_, i) => {
      const e = 6 + 16 * i;
      const size = buf[e] || 256;
      return {
        size,
        dir: buf.subarray(e, e + 12),
        data: buf.subarray(
          buf.readUInt32LE(e + 12),
          buf.readUInt32LE(e + 12) + buf.readUInt32LE(e + 8),
        ),
      };
    });
  const full = entries(readFileSync(join(out, "icon.ico")));
  const small = entries(readFileSync(join(tmp, "icon.ico")));
  const pick = (size) => {
    const e = small.find((s) => s.size === size);
    if (!e) throw new Error(`small icon has no ${size} px entry`);
    return e;
  };
  const chosen = full.map((e) => (e.size <= 32 ? pick(e.size) : e));
  const header = Buffer.alloc(6 + 16 * chosen.length);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(chosen.length, 4);
  let offset = header.length;
  chosen.forEach((e, i) => {
    const at = 6 + 16 * i;
    e.dir.copy(header, at);
    header.writeUInt32LE(e.data.length, at + 8);
    header.writeUInt32LE(offset, at + 12);
    offset += e.data.length;
  });
  writeFileSync(
    join(out, "icon.ico"),
    Buffer.concat([header, ...chosen.map((e) => e.data)]),
  );
  console.log(
    `icons: ${chosen.map((e) => `${e.size}${e.size <= 32 ? "s" : ""}`).join(" ")}`,
  );
} finally {
  rmSync(tmp, { recursive: true, force: true });
}
