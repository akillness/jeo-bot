// Devices, pairing, the connection and what the server sends.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { BASICS, GONE, HANGUL, asset, pageParts } from "./page-parts.mjs";

function loadQrMatrix() {
  const source = asset("app.js").split("/* --- QR code: begin")[1].split("/* --- QR code: end")[0];
  const code = source.slice(source.indexOf("*/") + 2);
  return vm.runInNewContext(`${code}\nqrMatrix`, { TextEncoder });
}

/* An independent reader: format bits, unmasking, block order, error codes, then the text. */
function readQr(grid) {
  const size = grid.length;
  const version = (size - 17) / 4;
  let format = 0;
  for (let i = 0; i < 6; i += 1) format |= grid[i][8] << i;
  format |= grid[7][8] << 6;
  format |= grid[8][8] << 7;
  format |= grid[8][7] << 8;
  for (let i = 9; i < 15; i += 1) format |= grid[8][14 - i] << i;
  let copy = 0;
  for (let i = 0; i < 8; i += 1) copy |= grid[8][size - 1 - i] << i;
  for (let i = 8; i < 15; i += 1) copy |= grid[size - 15 + i][8] << i;
  assert.equal(copy, format, "both copies of the format agree");
  assert.equal(grid[size - 8][8], 1, "dark module");
  const plain = format ^ 0x5412;
  let rest = plain;
  for (let i = 14; i >= 10; i -= 1) if ((rest >> i) & 1) rest ^= 0x537 << (i - 10);
  assert.equal(rest, 0, "format bits are a valid code word");
  assert.equal(plain >> 13, 1, "error level L");
  const mask = (plain >> 10) & 7;

  const isFunction = (x, y) =>
    x === 6 ||
    y === 6 ||
    (x < 9 && y < 9) ||
    (x >= size - 8 && y < 9) ||
    (x < 9 && y >= size - 8) ||
    (version > 1 && Math.abs(x - (size - 7)) <= 2 && Math.abs(y - (size - 7)) <= 2);
  const flipped = [
    (i, j) => (i + j) % 2 === 0,
    (i) => i % 2 === 0,
    (i, j) => j % 3 === 0,
    (i, j) => (i + j) % 3 === 0,
    (i, j) => (Math.floor(i / 2) + Math.floor(j / 3)) % 2 === 0,
    (i, j) => ((i * j) % 2) + ((i * j) % 3) === 0,
    (i, j) => (((i * j) % 2) + ((i * j) % 3)) % 2 === 0,
    (i, j) => (((i + j) % 2) + ((i * j) % 3)) % 2 === 0
  ][mask];
  const bits = [];
  let up = true;
  for (let col = size - 1; col > 0; col -= 2) {
    if (col === 6) col = 5;
    for (let n = 0; n < size; n += 1) {
      const row = up ? size - 1 - n : n;
      for (const x of [col, col - 1]) {
        if (!isFunction(x, row)) bits.push(grid[row][x] ^ (flipped(row, x) ? 1 : 0));
      }
    }
    up = !up;
  }
  const words = [];
  for (let i = 0; i + 8 <= bits.length; i += 8) words.push(parseInt(bits.slice(i, i + 8).join(""), 2));

  const [dataLen, errorLen, blocks] = [
    [19, 7, 1],
    [34, 10, 1],
    [55, 15, 1],
    [80, 20, 1],
    [108, 26, 1],
    [68, 18, 2]
  ][version - 1];
  const exp = [1];
  for (let i = 1; i < 255; i += 1) exp.push((exp[i - 1] << 1) ^ (exp[i - 1] & 128 ? 0x11d : 0));
  const times = (a, b) => (a && b ? exp[(exp.indexOf(a) + exp.indexOf(b)) % 255] : 0);
  const data = [];
  for (let b = 0; b < blocks; b += 1) {
    const block = [];
    for (let i = 0; i < dataLen; i += 1) block.push(words[i * blocks + b]);
    data.push(...block);
    for (let i = 0; i < errorLen; i += 1) block.push(words[(dataLen + i) * blocks + b]);
    for (let e = 0; e < errorLen; e += 1) {
      const syndrome = block.reduce((sum, word) => times(sum, exp[e]) ^ word, 0);
      assert.equal(syndrome, 0, `block ${b} is a valid Reed-Solomon word`);
    }
  }
  const stream = data.map((w) => w.toString(2).padStart(8, "0")).join("");
  assert.equal(stream.slice(0, 4), "0100", "byte mode");
  const length = parseInt(stream.slice(4, 12), 2);
  const bytes = [];
  for (let i = 0; i < length; i += 1) bytes.push(parseInt(stream.slice(12 + i * 8, 20 + i * 8), 2));
  return Buffer.from(bytes).toString("utf8");
}

test("the QR encoder writes readable codes in every size it supports", () => {
  const qrMatrix = loadQrMatrix();
  const link = "https://my-mac.example.ts.net/#pair=ABCDE-FGH23";
  assert.equal(readQr(qrMatrix(link)), link);
  for (const length of [1, 17, 18, 32, 33, 53, 54, 78, 79, 106, 107, 134]) {
    const text = Array.from({ length }, (_, i) => String.fromCharCode(33 + ((i * 7) % 90))).join("");
    assert.equal(readQr(qrMatrix(text)), text, `${length} bytes`);
  }
  assert.equal(qrMatrix("x".repeat(135)), null);
});

test("an address or a number of days that is refused is explained with the words of the page", async () => {
  for (const lang of ["en", "ko"]) {
    let data;
    const toasts = [];
    const { page, texts } = pageParts([...BASICS, "postHosting"], {
      hostingUi: {}, state: { authenticated: true }, apiFetch: async () => ({ ok: false, status: 400, data }),
      showToast: (text) => toasts.push(text)
    }, lang);
    for (const reason of ["https", "port", "host", "ip", "localhost", "days"]) {
      data = { error: "invalid_config", reason, message: "public_origin must look like https://bots.example.com" };
      await page.postHosting("/config", {});
      const [text] = toasts.splice(0);
      assert.ok(text.includes(texts[reason === "days" ? "hostTtlLabel" : "hostAddressLabel"]), `${lang} ${reason}: ${text}`);
      assert.ok(!/public_origin|device_ttl|[{}]/.test(text), text);
      assert.equal(HANGUL.test(text), lang === "ko");
    }
    data = { error: "invalid_config", reason: "file", message: "team.toml: line 3" };
    await page.postHosting("/config", {});
    assert.deepEqual(toasts, ["team.toml: line 3"], "a broken file has its own message");
  }
});

test("the tasks of a bot that was removed elsewhere leave the page with it", () => {
  const state = {
    bots: [{ slug: "jeo" }, { slug: "dalkak" }], tasksById: new Map(), taskEventsById: new Map([[44, []]]),
    selectedBot: "jeo", selectedTaskId: 44, replyParentId: 44, thinkingLevels: [], profiles: [], goneBots: new Set()
  };
  let closed = 0;
  let asked = 0;
  const { page } = pageParts([...BASICS, ...GONE, "applySnapshot", "upsertTask"], {
    state, closeInspector: () => { closed += 1; }, connectSse: () => { asked += 1; }
  });
  const add = (id, bot_slug) => state.tasksById.set(id, { id, bot_slug, state: "needs_confirm" });
  add(43, "jeo");
  add(44, "dalkak");
  // The server still lists this task, although it no longer knows its bot.
  add(45, "old");
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "dalkak" }, { slug: "tok" }] }, false);
  assert.deepEqual([...state.tasksById.keys()], [43, 44, 45]);
  page.applySnapshot({ counts: {} }, false);
  assert.equal(state.tasksById.size, 3, "without a list of bots nothing is known about them");
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }], counts: {} }, false);
  assert.deepEqual([...state.tasksById.keys()], [43, 45]);
  assert.equal(state.taskEventsById.size, 0);
  assert.deepEqual([state.selectedTaskId, state.replyParentId, closed], [null, null, 1], "nothing on the page points to it");
  // The file of a bot could not be read for a moment. The page asks for everything once more.
  assert.equal(asked, 0);
  page.applySnapshot({ bots: [{ slug: "tok" }] }, false);
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }] }, false);
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }] }, false);
  assert.equal(asked, 1);
  // Every answer with a list of bots goes the same way.
  assert.doesNotMatch(asset("app.js"), /state\.bots = (res\.data|payload)\.bots/);
});

test("a page under an address that is no longer the saved one says so", () => {
  for (const [lang, sentence] of [["en", /^The address of this page is not the one saved in JeoBts\./], ["ko", /^이 페이지의 주소가 JeoBts에 저장된 주소와 다릅니다\./]]) {
    const { page } = pageParts([...BASICS, "isTaskGone", "extractErrMsg"], {}, lang);
    assert.match(page.extractErrMsg({ error: "invalid_host" }, 403), sentence);
  }
});
