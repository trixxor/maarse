// Checks the web client's regionId() against maarse-core/tests/region_vectors.json.
// The function is extracted from maarse-client/index.html (between the region-id:begin and
// region-id:end markers), so the test always runs the shipped code.
// Run: node tools/region_id_test.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const html = fs.readFileSync(path.join(root, "maarse-client", "index.html"), "utf8");
const m = /\/\/ region-id:begin[^\n]*\n([\s\S]*?)\/\/ region-id:end/.exec(html);
if (!m) { console.error("region-id markers not found in index.html"); process.exit(1); }
const regionId = new Function(m[1] + "\nreturn regionId;")();
const vectors = JSON.parse(fs.readFileSync(path.join(root, "maarse-core", "tests", "region_vectors.json"), "utf8")).vectors;
let bad = 0;
for (const v of vectors) {
  const got = regionId(v.name);
  if (got !== v.id) { bad++; console.error(`FAIL ${JSON.stringify(v.name)}: got ${got}, want ${v.id}`); }
}
if (regionId("") !== 0) { bad++; console.error("FAIL empty name must give 0"); }
console.log(`${vectors.length - bad}/${vectors.length} vectors ok`);
process.exit(bad ? 1 : 0);
