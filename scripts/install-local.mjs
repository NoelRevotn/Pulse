// Builds Pulse from this checkout and installs it as the copy Claude Code
// runs (~/.pulse/bin), then opens the new bar. For trying changes in the real
// app; `pulse setup` must have run once so the hooks point there.
// Run: npm run install:local
import { execSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const WIN = process.platform === "win32";
const root = fileURLToPath(new URL("..", import.meta.url));
const pulseDir = join(homedir(), ".pulse");
const exe = join(pulseDir, "bin", WIN ? "pulse.exe" : "pulse");
const built = join(root, "src-tauri", "target", "release", WIN ? "pulse.exe" : "pulse");

// The frontend first (beforeBuildCommand), then the release exe; no installer.
execSync("npm run tauri build -- --no-bundle", { cwd: root, stdio: "inherit" });

// Close the running bar, only if its pid is still Pulse (the id may be reused).
try {
  const pid = Number(readFileSync(join(pulseDir, "bar.pid"), "utf8").trim());
  const name = WIN
    ? execSync(`tasklist /FI "PID eq ${pid}" /FO CSV /NH`, { encoding: "utf8" })
    : execSync(`ps -p ${pid} -o comm=`, { encoding: "utf8" });
  if (/pulse/i.test(name)) {
    process.kill(pid);
    // Give it a moment to let go of the exe and its lock.
    execSync(WIN ? "ping -n 2 127.0.0.1 >NUL" : "sleep 1");
  }
} catch {
  // No pid file or no such process: no bar running.
}

mkdirSync(join(pulseDir, "bin"), { recursive: true });
// Windows may still hold the old copy: move it aside, as setup does.
if (existsSync(exe)) {
  rmSync(`${exe}.old`, { force: true });
  try {
    renameSync(exe, `${exe}.old`);
  } catch {}
}
copyFileSync(built, exe);
spawn(exe, ["--bar"], { detached: true, stdio: "ignore" }).unref();
console.log(`Installed ${exe} and opened the bar.`);
