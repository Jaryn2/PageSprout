// Run with a static server and Chrome. See the CI workflow for setup.
import { createRequire } from "node:module";
import assert from "node:assert/strict";
const require = createRequire(import.meta.url);
const { chromium } = require("playwright-core");
const browser = await chromium.launch(
  process.env.CHROME
    ? { executablePath: process.env.CHROME }
    : { channel: "chrome" },
);
const errors = [];
try {
  for (const width of [1240, 390, 320]) {
    const p = await browser.newPage({
      viewport: { width, height: 880 },
      reducedMotion: "reduce",
    });
    p.setDefaultTimeout(7000);
    p.on("pageerror", (e) => errors.push(e.message));
    await p.goto(process.argv[2] || "http://127.0.0.1:8118/");
    await p.addScriptTag({ path: require.resolve("axe-core/axe.min.js") });
    const $ = (selector) => p.locator(selector);
    const text = (selector) => $(selector).innerText();
    const enter = async (selector) => {
      await $(selector).focus();
      assert.ok(
        await $(selector).evaluate(
          (b) =>
            b.matches(":focus-visible") &&
            getComputedStyle(b).outlineStyle !== "none",
        ),
      );
      await p.keyboard.press("Enter");
    };
    const check = async () => {
      const issues = await p.evaluate(async () =>
        (
          await axe.run(document, {
            runOnly: {
              type: "tag",
              values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"],
            },
          })
        ).violations.map((v) => [v.id, v.nodes[0].target]),
      );
      if (issues.length) errors.push({ width, issues });
      assert.equal(
        await p.evaluate(() => document.documentElement.scrollWidth),
        width,
      );
    };
    const capture = async () => {
      if (width === 1240 && process.env.PREVIEW) {
        await p.evaluate(() => document.activeElement.blur());
        await p.screenshot({ path: process.env.PREVIEW, fullPage: true });
      }
      await check();
    };
    await p.keyboard.press("Tab");

    await p.waitForFunction(
      () => document.querySelector("#next").disabled === false,
    );
    await enter("#next");
    assert.equal(await $("#map .branch").count(), 1);
    await capture();
    await enter("#run");
    assert.match(await text("#response"), /Item 25/);
    await enter("#next");
    assert.equal(await $("#map .branch").count(), 0);
    await $("#command").fill("GET 25");
    await enter("#run");
    assert.match(await text("#message"), /0 rows/);
    await $("#command").fill("COMMIT");
    await enter("#run");
    assert.match(await text("#message"), /Check/);
    await enter("#reset");
    await p.waitForFunction(
      () => document.querySelector("#phase").textContent === "Committed",
    );

    await check();
    await p.close();
    console.log(width, "px checked");
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
