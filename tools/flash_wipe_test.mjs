// "Erase everything" in the USB flashers, against the flash map: the numbers in
// flash.html and FlashProtocol.kt are those of maarse-nrfboot, and the file the
// web flasher makes differs from the firmware file in the request alone.
// Usage: node tools/flash_wipe_test.mjs [a real firmware .uf2]
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import vm from "node:vm";

const read = path => readFileSync(new URL("../" + path, import.meta.url), "utf8");
const rust = read("maarse-nrfboot/src/lib.rs");
const html = read("maarse-client/flash.html");
const kotlin = read("android/app/src/main/java/dk/maarse/app/FlashProtocol.kt");

// The map, worked out from the Rust constants (numbers, sums and products).
const map = {};
for (const [, name, expr] of rust.matchAll(/pub const (\w+): u32 = ([\w +*-]+);/g)) {
  map[name] = vm.runInNewContext(expr, { ...map });
}
const magic = /WIPE_MAGIC: \[u8; 16\] = \*b"([^"]{16})"/.exec(rust)[1];
assert.equal(map.WIPE_MARK, map.STATE + map.STATE_SIZE - 16);
assert.equal(map.DATA, map.MAIL);
assert.ok(map.STAGING + map.STAGING_SIZE <= map.DATA, "the erase reaches a firmware slot");
// The UF2 bootloaders accept blocks below 0xAD000 (0.4.x) or 0xEA000 (later).
assert.ok(map.WIPE_MARK + 16 <= 0xAD000, "the bootloader would refuse the request");

assert.equal(Number(/NRF_WIPE_MARK = (0x[0-9A-Fa-f]+)/.exec(html)[1]), map.WIPE_MARK);
assert.equal(/NRF_WIPE_MAGIC = "([^"]+)"/.exec(html)[1], magic);
assert.equal(Number(/NRF_WIPE_MARK = (0x[0-9A-Fa-f]+)L/.exec(kotlin)[1]), map.WIPE_MARK);
assert.equal(/NRF_WIPE_MAGIC = "([^"]+)"/.exec(kotlin)[1], magic);

// The whole page script parses.
new vm.Script("(async () => {" + /<script type="module">([\s\S]*?)<\/script>/.exec(html)[1] + "})");

const code = html.slice(html.indexOf("// BEGIN-WIPE"), html.indexOf("// END-WIPE"));
const rd32 = /const rd32 = .*;/.exec(html)[0];
const uf2Wipe = vm.runInNewContext(`${rd32}\n${code}\nuf2Wipe`, { Uint8Array });

// A firmware file as maarse-uf2 makes it: 256 byte blocks from the guard up.
function uf2(withMagic) {
  const pages = (map.APP - map.GUARD) / 256 + 4;
  const flat = new Uint8Array(pages * 256).fill(0xFF);
  // Across a block boundary, as it may lie in a real guard.
  if (withMagic) flat.set(Buffer.from(magic), 0x3F8);
  const out = new Uint8Array(pages * 512);
  const v = new DataView(out.buffer);
  for (let i = 0; i < pages; i++) {
    [0x0A324655, 0x9E5D5157, 0x2000, map.GUARD + i * 256, 256, i, pages, 0xADA52840].forEach((w, k) => v.setUint32(i * 512 + 4 * k, w, true));
    out.set(flat.subarray(i * 256, (i + 1) * 256), i * 512 + 32);
    v.setUint32(i * 512 + 508, 0x0AB16F30, true);
  }
  return out;
}

// The addresses at which two UF2 files differ; block headers must be equal.
function changed(a, b) {
  assert.equal(a.length, b.length);
  const at = [];
  for (let i = 0; i < a.length; i++) {
    if (a[i] === b[i]) continue;
    const block = i - i % 512, inBlock = i % 512 - 32;
    assert.ok(inBlock >= 0 && inBlock < 256, "a block header changed");
    at.push(new DataView(a.buffer, a.byteOffset).getUint32(block + 12, true) + inBlock);
  }
  return at;
}

function check(file, what) {
  const before = file.slice();
  const out = uf2Wipe(file);
  assert.ok(out, what + ": refused");
  assert.deepEqual(file, before, what + ": the chosen file was changed");
  const at = changed(file, out);
  assert.ok(at.length > 0 && at.every(a => a >= map.WIPE_MARK && a < map.WIPE_MARK + 16), what + ": changed outside the request");
  const block = [...Array(out.length / 512).keys()].map(i => i * 512).find(o => new DataView(out.buffer).getUint32(o + 12, true) === map.WIPE_MARK - map.WIPE_MARK % 256);
  assert.equal(Buffer.from(out.subarray(block + 32 + map.WIPE_MARK % 256, block + 32 + map.WIPE_MARK % 256 + 16)).toString(), magic);
}

check(uf2(true), "made file");
assert.equal(uf2Wipe(uf2(false)), null, "a guard that cannot erase was accepted");
assert.equal(uf2Wipe(uf2(true).subarray(0, 512 * 8)), null, "a file without the state page was accepted");
if (process.argv[2]) check(new Uint8Array(readFileSync(process.argv[2])), process.argv[2]);
console.log("OK  erase request: flash map, web flasher and Android agree");
