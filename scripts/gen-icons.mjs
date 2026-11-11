// `tauri icon` also emits macOS, iOS, Android and Store assets; only the files
// referenced by tauri.conf.json are copied back.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const iconsDir = join(root, "src-tauri", "icons");
const tauriCli = join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
const outDir = mkdtempSync(join(tmpdir(), "ais-icons-"));

try {
  execFileSync(process.execPath, [tauriCli, "icon", join(iconsDir, "icon.svg"), "-o", outDir], {
    cwd: root,
    stdio: ["ignore", "ignore", "inherit"],
  });
  for (const name of ["icon.ico", "icon.png"]) {
    copyFileSync(join(outDir, name), join(iconsDir, name));
  }
} finally {
  rmSync(outDir, { recursive: true, force: true });
}
