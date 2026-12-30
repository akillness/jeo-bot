// What the tests of the page share.
import { readFileSync, readdirSync } from "node:fs";

const ASSETS = new URL("../crates/jeo-bot-orch/assets/", import.meta.url);
/* These two are cut into parts. The server joins them by name, see page_files.rs. */
const PARTS = { "app.js": "app/", "app.css": "css/" };

// Git on Windows may check the files out with CRLF.
const read = (path) => readFileSync(new URL(path, ASSETS), "utf8").replaceAll("\r\n", "\n");

export function asset(name) {
  const folder = PARTS[name];
  if (!folder) return read(name);
  return readdirSync(new URL(folder, ASSETS)).sort().map((file) => read(folder + file)).join("");
}
