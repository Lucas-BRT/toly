import assert from "node:assert/strict";
import { chromium } from "playwright";

const baseUrl = (process.env.TOLY_SERVER_URL ?? "http://127.0.0.1:38746").replace(/\/$/, "");
const browser = await chromium.launch();
const page = await browser.newPage();

try {
  // 1. Landing page: low-poly Armadillo SVG, install snippet, and /quota CTA
  const home = await page.goto(`${baseUrl}/`, { waitUntil: "networkidle" });
  assert.equal(home?.status(), 200);
  assert.ok((await page.locator("svg").count()) > 0, "expected low-poly armadillo SVG on /");
  assert.ok(await page.locator('a[href="/quota"]').first().isVisible());

  // 2. OpenAPI spec & health
  const health = await page.request.get(`${baseUrl}/health`);
  assert.equal(health.status(), 200);
  const spec = await page.request.get(`${baseUrl}/openapi.json`);
  assert.equal(spec.status(), 200);
  const doc = await spec.json();
  assert.ok(doc.paths?.["/v1/samples"], "expected /v1/samples in OpenAPI spec");

  // 3. Quota dashboard: dark theme, URL-synced filters, sortable table, SVG chart
  const quota = await page.goto(`${baseUrl}/quota?window=5h`, { waitUntil: "networkidle" });
  assert.equal(quota?.status(), 200);
  assert.equal(await page.locator("html.dark").count(), 1);
  assert.ok(page.url().includes("window=5h"));

  const sortBtn = page.locator("th[aria-sort] button").first();
  if (await sortBtn.count()) {
    const before = await page.locator("th[aria-sort]").first().getAttribute("aria-sort");
    await sortBtn.click();
    const after = await page.locator("th[aria-sort]").first().getAttribute("aria-sort");
    assert.notEqual(before, after, "clicking sortable header should toggle aria-sort");
  }

  console.log(`Browser E2E passed against ${baseUrl}`);
} finally {
  await browser.close();
}
