import assert from "node:assert/strict";
import { test } from "node:test";
import { browsePage, pageUrl, publicAddress, renderDocument } from "../src/browser.ts";

test("Chromium で本文を読み、同じページからたどれるリンクを絶対 URL にする", async () => {
  const reading = await renderDocument({
    url: "https://example.org/articles/tea#intro", contentType: "text/html; charset=utf-8",
    body: Buffer.from('<title>お茶</title><main>紅茶の資料 <a href="leaves">茶葉</a><p hidden>非表示</p></main><script>document.body.innerHTML="別の本文"</script>'),
  }, AbortSignal.timeout(10000));
  assert.equal(reading.title, "お茶");
  assert.equal(reading.url, "https://example.org/articles/tea#intro");
  assert.match(reading.text, /紅茶の資料/);
  assert.doesNotMatch(reading.text, /非表示|別の本文/);
  assert.deepEqual(reading.links, [{ text: "茶葉", url: "https://example.org/articles/leaves" }]);
});

test("公開 HTTPS だけを読み、閉じたネットワークには接続しない", async () => {
  for (const input of ["file:///etc/hosts", "http://example.org", "https://u:p@example.org", "https://example.org:4433"]) {
    assert.throws(() => pageUrl(input));
  }
  for (const address of ["127.0.0.1", "0.0.0.0", "::1", "100.64.0.1", "169.254.1.1", "10.0.0.1", "::ffff:127.0.0.1", "fd00::2"]) {
    assert.equal(publicAddress(address), false);
  }
  await assert.rejects(browsePage("https://127.0.0.1/", new AbortController().signal), /not a public address/);
  await assert.rejects(browsePage("https://example.org/", AbortSignal.abort()), /abort/i);
});
