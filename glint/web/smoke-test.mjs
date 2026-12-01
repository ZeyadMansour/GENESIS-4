// Browser smoke test: serves web/dist, opens it in headless Chromium with
// WebGPU enabled, and asserts that
//   1. the GPU hash self-test is bit-exact with the CPU reference,
//   2. the progressive render accumulates the triangle (checked by reading
//      back the accumulation buffer: headless Chromium + SwiftShader does not
//      composite WebGPU canvases, so canvas pixels read as 0 even for a plain
//      clear — see docs/web.md),
//   3. a simulated device loss is recovered from automatically.
// Usage: npm run build && node smoke-test.mjs [--screenshot out.png]
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname, join, normalize } from 'node:path';
import { createRequire } from 'node:module';

// Prefer a local devDependency; fall back to a global install (NODE_PATH).
const { chromium } = await import('playwright').catch(() => createRequire(import.meta.url)('playwright'));

const DIST = new URL('./dist/', import.meta.url).pathname;
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css' };

const server = createServer(async (req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname)).replace(/^(\.\.[/\\])+/, '');
  try {
    const file = join(DIST, path === '/' ? 'index.html' : path);
    const body = await readFile(file);
    res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream' });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(0);
const url = `http://127.0.0.1:${server.address().port}/`;

const browser = await chromium.launch({
  args: [
    '--enable-unsafe-webgpu',
    '--enable-features=Vulkan,WebGPUService',
    '--use-angle=vulkan',
    '--enable-unsafe-swiftshader',
    '--ignore-gpu-blocklist',
  ],
});
let failed = false;
const check = (ok, msg) => { console.log(`${ok ? 'ok  ' : 'FAIL'} ${msg}`); if (!ok) failed = true; };
try {
  const page = await browser.newPage({ viewport: { width: 1100, height: 1000 } });
  page.on('console', (m) => console.log(`  [console.${m.type()}] ${m.text()}`));
  page.on('pageerror', (e) => console.log(`  [pageerror] ${e.message}`));
  await page.goto(url);
  const hasGpu = await page.evaluate(() => 'gpu' in navigator && navigator.gpu.requestAdapter().then((a) => !!a));
  check(hasGpu, 'navigator.gpu adapter available');
  const r = await page.evaluate(() => window.glintSmoke);
  console.log(r.capabilities ?? r.error);
  check(r.passed === true && r.mismatches === 0, `GPU hash self-test bit-exact (mismatches=${r.mismatches})`);

  await page.waitForFunction(() => parseInt(document.getElementById('status').textContent) >= 32, null, { timeout: 30000 });
  const probe = () => page.evaluate(async () => {
    const c = document.getElementById('view');
    const centre = await window.glint.readPixel(c.width / 2, c.height / 2);
    const corner = await window.glint.readPixel(2, 2);
    return { centre, corner };
  });
  const lum = (p) => p.rgb[0] + p.rgb[1] + p.rgb[2];
  const px = await probe();
  check(px.centre.samples >= 32, `accumulated ${px.centre.samples} samples`);
  check(lum(px.centre) > 1.0, `triangle at centre, linear rgb ${px.centre.rgb.map((v) => v.toFixed(3))}`);
  check(lum(px.corner) < 0.5 && lum(px.corner) > 0.3, `background at corner, linear rgb ${px.corner.rgb.map((v) => v.toFixed(3))}`);

  await page.click('#lose');
  await page.waitForFunction(() => document.getElementById('log').textContent.includes('recovered'), null, { timeout: 30000 });
  await page.waitForFunction(() => parseInt(document.getElementById('status').textContent) >= 8, null, { timeout: 30000 });
  const after = await probe();
  check(lum(after.centre) > 1.0 && after.centre.samples >= 8, `rendering resumed after device loss (${after.centre.samples} spp)`);

  const shot = process.argv.indexOf('--screenshot');
  if (shot > 0) await page.screenshot({ path: process.argv[shot + 1], fullPage: true });
} catch (e) {
  check(false, e.message);
} finally {
  await browser.close();
  server.close();
}
process.exit(failed ? 1 : 0);
