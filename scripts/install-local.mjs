// Builds Pulse from this checkout and installs it as the copy Claude Code
// runs (~/.pulse/bin), then opens the new bar. For trying changes in the real
// app; `pulse setup` must have run once so the hooks point there.
// Run: npm run install:local
import { execSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";

const WIN = process.platform === "win32";
const NAME = WIN ? "pulse.exe" : "pulse";
const root = fileURLToPath(new URL("..", import.meta.url));
const pulseDir = join(homedir(), ".pulse");
const exe = join(pulseDir, "bin", NAME);
const built = join(root, "src-tauri", "target", "release", NAME);

// The frontend first (beforeBuildCommand), then the release exe; no installer.
// A failed build stops here, before anything installed is touched.
execSync("npm run tauri build -- --no-bundle", { cwd: root, stdio: "inherit" });
if (!existsSync(built)) throw new Error(`No build at ${built} (is CARGO_TARGET_DIR set?)`);

// Staged next to the target first, so a failed copy leaves the installed one as it was.
mkdirSync(join(pulseDir, "bin"), { recursive: true });
copyFileSync(built, `${exe}.new`);

/** The running bar's pid, only if that process is still Pulse (ids get reused). */
function barPid() {
  try {
    const pid = Number(readFileSync(join(pulseDir, "bar.pid"), "utf8").trim());
    if (!(pid > 0)) return null;
    const name = WIN
      ? execSync(`tasklist /FI "PID eq ${pid}" /FO CSV /NH`, { encoding: "utf8" })
          .split(",")[0]
          .replaceAll('"', "")
      : basename(execSync(`ps -p ${pid} -o comm=`, { encoding: "utf8" }).trim());
    return name.toLowerCase() === NAME ? pid : null;
  } catch {
    return null; // no pid file or no such process: no bar running
  }
}
const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

const pid = barPid();
if (pid) {
  process.kill(pid);
  // Up to 3 s for it to go, as uninstall waits (launch::stop_bar).
  const nap = new Int32Array(new SharedArrayBuffer(4));
  for (let i = 0; i < 30 && alive(pid); i++) Atomics.wait(nap, 0, 0, 100);
  if (alive(pid)) throw new Error(`The running bar (pid ${pid}) did not close; nothing was replaced.`);
}

// Windows may still hold the old copy: move it aside, as setup does, and put it back on failure.
try {
  rmSync(`${exe}.old`, { force: true });
} catch {}
const hadOld = existsSync(exe);
if (hadOld) renameSync(exe, `${exe}.old`);
try {
  renameSync(`${exe}.new`, exe);
} catch (e) {
  if (hadOld) renameSync(`${exe}.old`, exe);
  throw e;
}

spawn(exe, ["--bar"], { detached: true, stdio: "ignore" })
  .on("error", (e) => console.error(`Installed ${exe}, but it did not start: ${e.message}`))
  .unref();
console.log(`Installed ${exe} and opened the bar.`);
