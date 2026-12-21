import test from "node:test";
import assert from "node:assert/strict";
import { mergeYoutubeProgress } from "../src/lib/youtube-progress.js";

const progress = (overrides = {}) => ({
  percent: null,
  downloaded: 0,
  total: 0,
  speed: "",
  eta: "",
  state: "downloading",
  ...overrides,
});

test("progresso de disco não faz a barra recuar após o hook de rede", () => {
  const network = progress({ percent: 62, downloaded: 620, total: 1000, speed: "2 MB/s" });
  const disk = progress({ percent: 38, downloaded: 540, total: 1000, state: "writing_file" });
  const merged = mergeYoutubeProgress(network, disk);
  assert.equal(merged.percent, 62);
  assert.equal(merged.downloaded, 620);
  assert.equal(merged.speed, "2 MB/s");
});

test("troca de total preserva o maior percentual e bytes conhecidos", () => {
  const previous = progress({ percent: 78, downloaded: 7_800, total: 10_000 });
  const next = progress({ percent: 51, downloaded: 8_100, total: 16_000 });
  const merged = mergeYoutubeProgress(previous, next);
  assert.equal(merged.percent, 78);
  assert.equal(merged.downloaded, 8_100);
  assert.equal(merged.total, 16_000);
});

test("percentual fica indeterminado até haver dados e nunca antecipa 100%", () => {
  const start = progress({ state: "connecting" });
  assert.equal(mergeYoutubeProgress(start, progress({ state: "downloading" })).percent, null);
  const almost = mergeYoutubeProgress(
    progress({ percent: 99.9, downloaded: 999, total: 1000 }),
    progress({ percent: 100, downloaded: 1000, total: 1000 })
  );
  assert.equal(almost.percent, 99.5);
});

test("somente evento terminal libera 100%", () => {
  const previous = progress({ percent: 99.5, downloaded: 995, total: 1000 });
  const finished = progress({ percent: 100, downloaded: 1200, total: 1200, state: "finished" });
  assert.equal(mergeYoutubeProgress(previous, finished), finished);
});
