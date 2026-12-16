// Checks the region lookup of the guided radio setup with known points (web client implementation).
// The Android implementation (RegionLookup.kt) has the same points in RegionLookupTest.kt.
// Run: node tools/regions_dk_test.mjs
import fs from "node:fs";
const html = fs.readFileSync(new URL("../maarse-client/index.html", import.meta.url), "utf8");
const data = JSON.parse(fs.readFileSync(new URL("../maarse-client/regions-dk.json", import.meta.url), "utf8")).regions;
const block = html.match(/\/\/ <regions-dk>[\s\S]*?\/\/ <\/regions-dk>/)[0];
const fn = html.match(/function regionOfPlace[\s\S]*?\n}\n/)[0];
const regionOfPlace = new Function(block + "\n" + fn + "\nreturn regionOfPlace;")();
const cases = [
  ["Aalborg", 57.048, 9.919, "nordjylland"], ["Aarhus", 56.157, 10.211, "midtjylland"], ["Odense", 55.403, 10.402, "syddanmark"],
  ["Roskilde", 55.642, 12.080, "sjaelland"], ["Copenhagen", 55.676, 12.568, "hovedstaden"], ["Ronne (Bornholm)", 55.100, 14.700, "hovedstaden"],
  ["Hamburg", 53.55, 9.99, null],
  // more points, including the edges
  ["Esbjerg", 55.476, 8.459, "syddanmark"], ["Viborg", 56.452, 9.402, "midtjylland"], ["Skagen", 57.720, 10.584, "nordjylland"],
  ["Samso (Kolby)", 55.815, 10.598, "midtjylland"], ["Koge", 55.458, 12.182, "sjaelland"], ["Helsingor", 56.036, 12.614, "hovedstaden"],
  ["Nykobing Falster", 54.769, 11.874, "sjaelland"], ["Sonderborg", 54.909, 9.792, "syddanmark"], ["Hjorring", 57.464, 9.982, "nordjylland"],
  ["Kolding", 55.490, 9.472, "syddanmark"], ["Herning", 56.139, 8.976, "midtjylland"], ["Koge Bugt harbour (water)", 55.50, 12.25, "sjaelland"],
  ["Flensburg (Germany)", 54.78, 9.43, null], ["Malmo (Sweden)", 55.605, 13.0, null], ["Oslo", 59.91, 10.75, null], ["NaN", NaN, 10, null],
];
let bad = 0;
for (const [n, la, lo, want] of cases) {
  const got = regionOfPlace(la, lo, data);
  if (got !== want) { bad++; console.log("FAIL", n, la, lo, "wanted", want, "got", got); }
}
// the inline copy must be the file
if (JSON.stringify(data) !== JSON.stringify(new Function(block + "\nreturn REGIONS_DK;")())) { bad++; console.log("FAIL inline copy differs from regions-dk.json"); }
console.log(bad ? bad + " failed" : "all " + cases.length + " points ok");
process.exit(bad ? 1 : 0);
