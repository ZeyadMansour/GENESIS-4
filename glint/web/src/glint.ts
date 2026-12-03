/**
 * Glint public TypeScript API (M0 surface).
 *
 * Wraps the wasm-bindgen module with a small, stable interface:
 * creation with clear errors, a time-budgeted progressive render loop,
 * a self-test, and automatic recovery from GPU device loss.
 *
 * Later milestones add loadScene / setEnvironment / camera / export
 * (brief §7) without changing what is here.
 */
import init, { GlintWeb } from './pkg/glint_web.js';

/** Options for {@link Glint.create}. */
export interface GlintOptions {
  /** RNG seed; same seed + scene + settings => same image. */
  seed?: number;
  /** Debug: intersect every triangle instead of traversing the BVH. */
  bruteForce?: boolean;
  /** Two-bounce preview (faster, noisier, not the reference image). Default false. */
  preview?: boolean;
  /** Built-in scene by name (e.g. `glass-water-caustic`); default: the Cornell box. */
  builtin?: string;
  /**
   * Engine mode bits for a built-in scene: 0 full, 1 preview, 2 ray-traced; plus 16 GPU ray
   * counting, 32 manifold NEE (M6), 64 path guiding (M6). Default 0.
   */
  mode?: number;
  /** Per-frame GPU budget in milliseconds for progressive sampling. */
  frameBudgetMs?: number;
  /** Called after each presented frame. */
  onProgress?: (p: { samples: number }) => void;
  /** Called on unrecoverable errors. */
  onError?: (e: Error) => void;
  /** Called after the device was lost and the engine rebuilt itself. */
  onRecovered?: () => void;
}

/** Result of {@link Glint.selfTest}. */
export interface SelfTestResult {
  count: number;
  dispatches: number;
  mismatches: number;
  passed: boolean;
  ms: number;
}

const DEFAULT_SEED = 0x6c696e74;
const DEFAULT_FRAME_BUDGET_MS = 8;
const MAX_SAMPLES_PER_FRAME = 16;

let wasmReady: Promise<unknown> | null = null;

/** Thrown when the browser has no WebGPU support. */
export class WebGpuUnavailableError extends Error {
  constructor() {
    super('WebGPU is not available in this browser. Use Chrome/Edge 113+, or enable WebGPU in Safari/Firefox.');
    this.name = 'WebGpuUnavailableError';
  }
}

export class Glint {
  private engine: GlintWeb;
  private raf = 0;
  private samplesPerFrame = 1;
  private disposed = false;

  private constructor(
    private readonly canvas: HTMLCanvasElement,
    engine: GlintWeb,
    private readonly opts: GlintOptions,
  ) {
    this.engine = engine;
  }

  /** Create an engine bound to `canvas`. */
  static async create(canvas: HTMLCanvasElement, opts: GlintOptions = {}): Promise<Glint> {
    if (!('gpu' in navigator)) throw new WebGpuUnavailableError();
    wasmReady ??= init();
    await wasmReady;
    const engine = opts.builtin !== undefined
      ? await GlintWeb.createBuiltin(canvas, opts.builtin, opts.mode ?? 0, 0)
      : await GlintWeb.create(canvas, opts.seed ?? DEFAULT_SEED, opts.bruteForce ?? false, opts.preview ?? false);
    return new Glint(canvas, engine, opts);
  }

  /** Adapter / feature / limit summary. */
  get capabilities(): string {
    return this.engine.capabilities();
  }

  /** Samples accumulated so far. */
  get samples(): number {
    return this.engine.samples;
  }

  /** Run the GPU hash kernel and compare bit-for-bit with the CPU. */
  async selfTest(count = 1 << 20, seed = 7): Promise<SelfTestResult> {
    const t0 = performance.now();
    const [n, dispatches, mismatches] = await this.exclusive((e) => e.selfTest(count, seed));
    return { count: n, dispatches, mismatches, passed: mismatches === 0, ms: performance.now() - t0 };
  }

  /**
   * Mean linear RGB and sample count of pixel (x, y), read back from the
   * accumulation buffer (ground truth, independent of tone mapping/canvas).
   */
  async readPixel(x: number, y: number): Promise<{ rgb: [number, number, number]; samples: number }> {
    const [r, g, b, n] = await this.exclusive((e) => e.readPixel(x, y));
    return { rgb: [r, g, b], samples: n };
  }

  /**
   * Run an async engine call with the render loop paused. wasm-bindgen async
   * methods borrow the engine across `await`; a concurrent `frame()` would
   * otherwise fail with "recursive use of an object".
   */
  private async exclusive<T>(fn: (e: GlintWeb) => Promise<T>): Promise<T> {
    const wasRunning = this.raf !== 0;
    this.stop();
    this.busy++;
    try {
      return await fn(this.engine);
    } finally {
      this.busy--;
      if (wasRunning && this.busy === 0) this.start();
    }
  }

  private busy = 0;

  /** Mean linear RGB over a pixel region (single readback; robust at low spp). */
  async readRegionMean(x: number, y: number, w: number, h: number): Promise<[number, number, number]> {
    const [r, g, b] = await this.exclusive((e) => e.readRegionMean(x, y, w, h));
    return [r, g, b];
  }

  /** Start the progressive render loop. */
  start(): void {
    if (this.raf || this.disposed) return;
    const budget = this.opts.frameBudgetMs ?? DEFAULT_FRAME_BUDGET_MS;
    const tick = () => {
      this.raf = requestAnimationFrame(tick);
      if (this.engine.isLost()) {
        void this.recover();
        return;
      }
      const t0 = performance.now();
      try {
        const samples = this.engine.frame(this.samplesPerFrame);
        this.opts.onProgress?.({ samples });
      } catch (e) {
        if (this.engine.isLost()) return void this.recover();
        this.stop();
        this.opts.onError?.(e as Error);
        return;
      }
      // Adaptive samples/frame: CPU-side submit time is a proxy until
      // timestamp-query based tuning lands (M2).
      const dt = performance.now() - t0;
      if (dt < budget * 0.5) this.samplesPerFrame = Math.min(this.samplesPerFrame * 2, MAX_SAMPLES_PER_FRAME);
      else if (dt > budget) this.samplesPerFrame = Math.max(1, this.samplesPerFrame >> 1);
    };
    this.raf = requestAnimationFrame(tick);
  }

  /** Stop the render loop (accumulation is kept). */
  stop(): void {
    cancelAnimationFrame(this.raf);
    this.raf = 0;
  }

  /** Restart accumulation from zero. */
  reset(): void {
    this.engine.reset();
  }

  /** Destroy the GPU device to test recovery. */
  simulateDeviceLoss(): void {
    this.engine.simulateDeviceLoss();
  }

  private recovering = false;
  private async recover(): Promise<void> {
    if (this.recovering || this.disposed) return;
    this.recovering = true;
    this.stop();
    try {
      this.engine.free();
      this.engine = await GlintWeb.create(
        this.canvas,
        this.opts.seed ?? DEFAULT_SEED,
        this.opts.bruteForce ?? false,
        this.opts.preview ?? false,
      );
      this.opts.onRecovered?.();
      this.start();
    } catch (e) {
      this.opts.onError?.(e as Error);
    } finally {
      this.recovering = false;
    }
  }

  /** Release all GPU resources. The instance is unusable afterwards. */
  dispose(): void {
    this.disposed = true;
    this.stop();
    this.engine.free();
  }
}
