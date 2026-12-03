// Phone benchmark page (standalone build). Same timing method as docs/benchmarks.md:
// warm up, then the median of five timed runs, each run = one block of samples plus one
// GPU sync (a readback), so the time includes the GPU work.
import init, { GlintWeb } from './pkg/glint_web.js';

const SCENE = 'glass-water-caustic';
const MODES: { label: string; mode: number }[] = [
  { label: 'Baseline (NEE + BSDF)', mode: 0 },
  { label: 'Manifold NEE', mode: 32 },
  { label: 'Path guiding', mode: 64 },
  { label: 'Manifold NEE + guiding', mode: 96 },
];
// ?quick=1 runs one mode with two samples per run, for checking the page itself.
const QUICK = new URLSearchParams(location.search).has('quick');
const SPP_PER_RUN = QUICK ? 2 : 8;
const RUNS = QUICK ? 2 : 5;
const WARMUP_MS = QUICK ? 0 : 1000;

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const canvas = $<HTMLCanvasElement>('view');
const statusEl = $('status');
const rowsEl = $('rows');
const logEl = $('log');
const runBtn = $<HTMLButtonElement>('run');
const copyBtn = $<HTMLButtonElement>('copy');
const deviceEl = $('device');

const lines: string[] = [];
const log = (s: string) => { lines.push(s); logEl.textContent = lines.join('\n'); };
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const median = (xs: number[]) => { const s = [...xs].sort((a, b) => a - b); return s[Math.floor(s.length / 2)]; };

type Row = { label: string; msPerSample: number; mpxSppPerS: number; runs: number[] };
const results: Row[] = [];

async function timeRun(engine: GlintWeb): Promise<number> {
  const t0 = performance.now();
  engine.frame(SPP_PER_RUN);
  await engine.readRegionMean(0, 0, 1, 1); // GPU sync
  return performance.now() - t0;
}

async function benchMode(label: string, mode: number): Promise<Row> {
  const engine = await GlintWeb.createBuiltin(canvas, SCENE, mode, 0);
  try {
    if (!$('device').dataset.set) {
      deviceEl.textContent = 'Device: ' + engine.adapterName;
      deviceEl.dataset.set = '1';
      log(engine.capabilities());
    }
    // Warm up (pipelines, shader compile, first frames).
    const w0 = performance.now();
    while (performance.now() - w0 < WARMUP_MS) await timeRun(engine);
    const runs: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      runs.push((await timeRun(engine)) / SPP_PER_RUN);
    }
    const ms = median(runs);
    const pixels = canvas.width * canvas.height;
    const row = { label, msPerSample: ms, mpxSppPerS: pixels / (ms / 1000) / 1e6, runs };
    log(`${label}: ${ms.toFixed(2)} ms/sample, runs ${runs.map((r) => r.toFixed(2)).join(', ')}`);
    return row;
  } finally {
    engine.free();
  }
}

function drawRows() {
  rowsEl.replaceChildren();
  for (const r of results) {
    const tr = document.createElement('tr');
    const cells = [r.label, r.msPerSample.toFixed(2), r.mpxSppPerS.toFixed(1), r.runs.map((x) => x.toFixed(2)).join(' / ')];
    for (const c of cells) { const td = document.createElement('td'); td.textContent = c; tr.append(td); }
    rowsEl.append(tr);
  }
}

runBtn.addEventListener('click', async () => {
  runBtn.disabled = true;
  copyBtn.disabled = true;
  results.length = 0;
  rowsEl.replaceChildren();
  statusEl.className = 'status';
  try {
    if (!('gpu' in navigator)) throw new Error('WebGPU is not available in this browser.');
    await init();
    for (const m of QUICK ? MODES.slice(0, 1) : MODES) {
      statusEl.textContent = `Running: ${m.label}…`;
      await sleep(0);
      results.push(await benchMode(m.label, m.mode));
      drawRows();
    }
    statusEl.textContent = 'Done';
    copyBtn.disabled = false;
  } catch (e) {
    statusEl.className = 'status err';
    statusEl.textContent = 'Failed: ' + (e as Error).message;
    log('error: ' + (e as Error).message);
  } finally {
    runBtn.disabled = false;
  }
});

copyBtn.addEventListener('click', async () => {
  const text = [
    `Glint phone benchmark, ${SCENE}, ${canvas.width}x${canvas.height} px, ${SPP_PER_RUN} spp per run, median of ${RUNS}`,
    deviceEl.textContent ?? '',
    ...results.map((r) => `${r.label}: ${r.msPerSample.toFixed(2)} ms/sample, ${r.mpxSppPerS.toFixed(1)} Mpx·spp/s`),
  ].join('\n');
  try {
    await navigator.clipboard.writeText(text);
    statusEl.textContent = 'Copied';
  } catch {
    statusEl.textContent = 'Copy blocked: select the table text instead';
  }
});
