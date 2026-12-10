import {
  buildAllCalligraphyData,
  pointOnChain,
  segDistToT,
  subCubic,
} from "./paths.js";

// ============================================================================
// Tauri v2 bridge (also works standalone in headless Edge / browser)
// ============================================================================
const tauriCore = window.__TAURI__?.core;
const tauriEvent = window.__TAURI__?.event;

async function safeInvoke(cmd, args = {}) {
  if (!tauriCore) return null;
  try {
    return await tauriCore.invoke(cmd, args);
  } catch (err) {
    console.warn("Tauri invoke failed:", cmd, err);
    return null;
  }
}

// ============================================================================
// Easing helpers
// ============================================================================
const clamp01 = (v) => (v <= 0 ? 0 : v >= 1 ? 1 : v);
const easeOutCubic = (t) => 1 - Math.pow(1 - t, 3);
const easeInOutCubic = (t) =>
  t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
const easeOutQuart = (t) => 1 - Math.pow(1 - t, 4);
const easeInCubic = (t) => t * t * t;

/**
 * Cubic Hermite easing with exact entry slope m0 and exit slope m1 on [0, 1].
 * Lets the retract start at the EXACT angular velocity of the cruising shimmer (C1-smooth)!
 */
function cubicHermite(t, m0, m1) {
  const u = clamp01(t);
  const u2 = u * u;
  const u3 = u2 * u;
  return (m0 + m1 - 2) * u3 + (3 - 2 * m0 - m1) * u2 + m0 * u;
}

/**
 * Trace an exact analytic sub-slice [distStart, distEnd] of a Cubic Bezier chain
 * using native `ctx.bezierCurveTo(...)` + exact de Casteljau subdivision.
 */
function traceBezierSlice(ctx, chainObj, distStart, distEnd) {
  const s = Math.max(0, Math.min(chainObj.totalLen, distStart));
  const e = Math.max(s, Math.min(chainObj.totalLen, distEnd));
  if (e - s < 0.2) return false;

  let started = false;
  const segs = chainObj.segs;
  for (let i = 0; i < segs.length; i++) {
    const seg = segs[i];
    if (seg.endDist <= s) continue;
    if (seg.startDist >= e) break;

    const localStart = Math.max(0, s - seg.startDist);
    const localEnd = Math.min(seg.len, e - seg.startDist);
    if (localEnd - localStart < 0.05) continue;

    let p0 = seg.p0;
    let c1 = seg.c1;
    let c2 = seg.c2;
    let p3 = seg.p3;

    if (localStart > 0.01 || localEnd < seg.len - 0.01) {
      const t0 = segDistToT(seg, localStart);
      const t1 = segDistToT(seg, localEnd);
      if (t1 - t0 < 1e-5) continue;
      [p0, c1, c2, p3] = subCubic(p0, c1, c2, p3, t0, t1);
    }

    if (!started) {
      ctx.beginPath();
      ctx.moveTo(p0[0], p0[1]);
      started = true;
    }
    ctx.bezierCurveTo(c1[0], c1[1], c2[0], c2[1], p3[0], p3[1]);
  }
  return started;
}

function traceWholeChain(ctx, chainObj, closePath = false) {
  const segs = chainObj.segs;
  if (segs.length === 0) return false;
  ctx.beginPath();
  ctx.moveTo(segs[0].p0[0], segs[0].p0[1]);
  for (let i = 0; i < segs.length; i++) {
    const seg = segs[i];
    ctx.bezierCurveTo(seg.c1[0], seg.c1[1], seg.c2[0], seg.c2[1], seg.p3[0], seg.p3[1]);
  }
  if (closePath) ctx.closePath();
  return true;
}

/**
 * Trace a single unbroken path along a closed Bezier chain over [rawStart, rawEnd],
 * seamlessly wrapping across the totalLen -> 0 seam with ZERO double-cap artifact!
 */
function traceWrappedChainSlice(ctx, chainObj, rawStart, rawEnd) {
  const total = chainObj.totalLen;
  const span = rawEnd - rawStart;
  if (span < 0.25 || total <= 0) return false;
  if (span >= total - 0.25) {
    return traceWholeChain(ctx, chainObj, true);
  }

  let started = false;
  const appendSpan = (s, e) => {
    const segs = chainObj.segs;
    for (let i = 0; i < segs.length; i++) {
      const seg = segs[i];
      if (seg.endDist <= s) continue;
      if (seg.startDist >= e) break;

      const localStart = Math.max(0, s - seg.startDist);
      const localEnd = Math.min(seg.len, e - seg.startDist);
      if (localEnd - localStart < 0.05) continue;

      let p0 = seg.p0;
      let c1 = seg.c1;
      let c2 = seg.c2;
      let p3 = seg.p3;

      if (localStart > 0.01 || localEnd < seg.len - 0.01) {
        const t0 = segDistToT(seg, localStart);
        const t1 = segDistToT(seg, localEnd);
        if (t1 - t0 < 1e-5) continue;
        [p0, c1, c2, p3] = subCubic(p0, c1, c2, p3, t0, t1);
      }

      if (!started) {
        ctx.beginPath();
        ctx.moveTo(p0[0], p0[1]);
        started = true;
      }
      ctx.bezierCurveTo(c1[0], c1[1], c2[0], c2[1], p3[0], p3[1]);
    }
  };

  const wStart = ((rawStart % total) + total) % total;
  const wEnd = wStart + span;
  if (wEnd <= total) {
    appendSpan(wStart, wEnd);
  } else {
    appendSpan(wStart, total);
    appendSpan(0, wEnd - total);
  }
  return started;
}

function sampleLogoColorAtY(y) {
  const stops = [
    [0.0, [255, 134, 62]],
    [0.18, [255, 98, 92]],
    [0.4, [255, 209, 92]],
    [0.62, [58, 210, 255]],
    [0.82, [74, 132, 255]],
    [1.0, [124, 92, 255]],
  ];
  const t = clamp01((y - 234) / (456 - 234));
  for (let i = 0; i < stops.length - 1; i++) {
    const [t0, c0] = stops[i];
    const [t1, c1] = stops[i + 1];
    if (t >= t0 && t <= t1) {
      const f = (t - t0) / (t1 - t0);
      const r = Math.round(c0[0] + (c1[0] - c0[0]) * f);
      const g = Math.round(c0[1] + (c1[1] - c0[1]) * f);
      const b = Math.round(c0[2] + (c1[2] - c0[2]) * f);
      return `rgb(${r},${g},${b})`;
    }
  }
  return "#7c5cff";
}

function makeOffscreen(w, h) {
  const c = document.createElement("canvas");
  c.width = Math.max(1, w);
  c.height = Math.max(1, h);
  const g = c.getContext("2d", { alpha: true });
  g.imageSmoothingEnabled = true;
  g.imageSmoothingQuality = "high";
  return { canvas: c, ctx: g };
}

// ============================================================================
// Main 2x-SSAA + Uniform Low-Res Gaussian Bloom Splash Controller
// ============================================================================
async function boot() {
  const params = new URLSearchParams(window.location.search);
  const debugFreeze = params.has("freeze") ? params.get("freeze") : null;

  let cfg = {
    greeting: "Welcome Anestis",
    speed: 1.0,
    min_logo_hold_ms: 380,
    allow_esc_skip: true,
    preview_mode: false,
    already_ready: false,
    maximized: false,
    corner_radius: 8,
  };

  const fromBackend = await safeInvoke("get_init_config");
  if (fromBackend) {
    cfg = { ...cfg, ...fromBackend };
  }

  if (cfg.preview_mode) {
    document.getElementById("preview-badge").hidden = false;
  }

  const speed = Math.max(0.4, Math.min(3.0, Number(cfg.speed) || 1.0));
  const useBespokeCalligraphy =
    (cfg.greeting || "").trim().toLowerCase() === "welcome anestis";

  const mainCanvas = document.getElementById("stage-canvas");
  const mainCtx = mainCanvas.getContext("2d", { alpha: true });

  // 1) 2x Supersampled analytic Bezier stroke buffer -> 16x effective edge anti-aliasing!
  const strokeLayer = makeOffscreen(2400, 1440);

  // 2) Dedicated low-res vector bloom buffer (~480x288, ~30x fewer pixels than full HiDPI!)
  //    Rendered directly from vectors (ZERO mipmap point-downsampling Moire beading!),
  //    then passed through a single ultra-fast isotropic Gaussian blur (<0.25ms -> full 144/240fps!).
  const bloomSrc = makeOffscreen(480, 288);
  const bloomTight = makeOffscreen(480, 288);
  const bloomWide = makeOffscreen(240, 144);

  const data = buildAllCalligraphyData();

  const VW = 1200;
  const VH = 720;

  let physW = 1200;
  let physH = 720;
  let dpr = 1;
  let ssaaMul = 2;
  let viewScale = 1;
  let viewOffsetX = 0;
  let viewOffsetY = 0;

  // Gradients bound in virtual 1200x720 coordinate space (reusable across contexts with same virtual transform)
  function createGradients(g) {
    const textGrad = g.createLinearGradient(185, 360, 952, 360);
    textGrad.addColorStop(0.0, "#ff4d8d");
    textGrad.addColorStop(0.17, "#ff7a52");
    textGrad.addColorStop(0.34, "#ffd15c");
    textGrad.addColorStop(0.52, "#4be39a");
    textGrad.addColorStop(0.69, "#3cd2ff");
    textGrad.addColorStop(0.85, "#5d8bff");
    textGrad.addColorStop(1.0, "#8f6bff");

    const bridgeStartPt = pointOnChain(data.bridgeChain, 0);
    const logoEntryPt = pointOnChain(data.logoChain, 0);
    const entryColor = sampleLogoColorAtY(logoEntryPt[1]);

    const bridgeGrad = g.createLinearGradient(
      bridgeStartPt[0],
      bridgeStartPt[1],
      logoEntryPt[0],
      logoEntryPt[1]
    );
    bridgeGrad.addColorStop(0.0, "#8f6bff");
    bridgeGrad.addColorStop(0.45, "#6b7eff");
    bridgeGrad.addColorStop(1.0, entryColor);

    const logoGrad = g.createLinearGradient(600, 234, 600, 456);
    logoGrad.addColorStop(0.0, "#ff863e");
    logoGrad.addColorStop(0.18, "#ff625c");
    logoGrad.addColorStop(0.4, "#ffd15c");
    logoGrad.addColorStop(0.62, "#3ad2ff");
    logoGrad.addColorStop(0.82, "#4a84ff");
    logoGrad.addColorStop(1.0, "#7c5cff");

    return { textGrad, bridgeGrad, logoGrad };
  }

  let strokeGrads = createGradients(strokeLayer.ctx);
  let bloomGrads = createGradients(bloomSrc.ctx);

  let onAfterResize = null;
  function resize() {
    dpr = window.devicePixelRatio || 1;
    const cssW = window.innerWidth || 1200;
    const cssH = window.innerHeight || 720;
    physW = Math.max(1, Math.round(cssW * dpr));
    physH = Math.max(1, Math.round(cssH * dpr));

    if (mainCanvas.width !== physW || mainCanvas.height !== physH) {
      mainCanvas.width = physW;
      mainCanvas.height = physH;
    }

    const desiredSsaa = dpr >= 2.0 ? 1.5 : 2.0;
    const maxW = 3840;
    ssaaMul = Math.min(desiredSsaa, maxW / Math.max(1, physW));
    const sw = Math.max(1, Math.round(physW * ssaaMul));
    const sh = Math.max(1, Math.round(physH * ssaaMul));
    if (strokeLayer.canvas.width !== sw || strokeLayer.canvas.height !== sh) {
      strokeLayer.canvas.width = sw;
      strokeLayer.canvas.height = sh;
    }

    // Match aspect ratio on low-res bloom canvases so Gaussian blur is 100% circular & isotropic
    const aspect = physW / Math.max(1, physH);
    const setBuf = (buf, h) => {
      const bw = Math.max(32, Math.round(h * aspect));
      if (buf.canvas.width !== bw || buf.canvas.height !== h) {
        buf.canvas.width = bw;
        buf.canvas.height = h;
      }
      buf.ctx.imageSmoothingEnabled = true;
      buf.ctx.imageSmoothingQuality = "high";
    };
    setBuf(bloomSrc, 288);
    setBuf(bloomTight, 288);
    setBuf(bloomWide, 144);

    mainCtx.imageSmoothingEnabled = true;
    mainCtx.imageSmoothingQuality = "high";
    strokeLayer.ctx.imageSmoothingEnabled = true;
    strokeLayer.ctx.imageSmoothingQuality = "high";

    viewScale = Math.min(physW / VW, physH / VH);
    viewOffsetX = (physW - VW * viewScale) * 0.5;
    viewOffsetY = (physH - VH * viewScale) * 0.5;

    strokeGrads = createGradients(strokeLayer.ctx);
    bloomGrads = createGradients(bloomSrc.ctx);
    if (onAfterResize) onAfterResize();
  }

  let pendingResize = false;
  resize();
  window.addEventListener("resize", () => {
    if (debugFreeze !== null) {
      resize();
    } else {
      // NEVER clear mainCanvas.width asynchronously between rAF frames!
      // Apply resize synchronously right before painting inside tick() -> zero 1-frame transparent flicker!
      pendingResize = true;
    }
  });

  // Timeline (ms / speed)
  const T = {
    // Native Windows 11 Fluent open curve (~260ms smooth scale 0.955->1.0 + y +8px->0 + opacity 0->1)
    openAnimMs: 260,
    welcomeStart: 300 / speed,
    welcomeEnd: 2100 / speed,
    anestisStart: 2160 / speed,
    anestisEnd: 3540 / speed,
    retractWelcomeStart: 3460 / speed,
    retractWelcomeEnd: 4100 / speed,
    morphStart: 3540 / speed,
    morphTailStart: 3900 / speed,
    // Finish retracting the bridge slightly BEFORE the pen rounds the bottom-left foot
    morphTailEnd: 5000 / speed,
    morphEnd: 5260 / speed,
    dissolveDuration: 1260,
    skipDuration: 260,
  };

  let agyReady = Boolean(cfg.already_ready);
  let phase = "INTRO";
  let frameReadyNotified = false;
  let splashVisibleNotified = false;
  let paintedFrames = 0;
  let logoCompleteNotified = false;
  let holdStartMs = 0;
  let exitTargetHoldMs = null;
  let dissolveStartMs = 0;
  let dissolveDurationMs = T.dissolveDuration;
  let wasSkipped = false;
  let lastHoldVisual = {
    ambientIntensity: 0.66,
    ambientScale: 1.0,
    bloomStrength: 0.95,
    shimmerCycle: -1,
    shimmerIntensity: 0,
  };
  let dissolveFrom = { ...lastHoldVisual };

  const SHIMMER_PERIOD_MS = 1650;
  // Center the pulse right at the Logo loop closure point (dist = 0) at holdElapsedMs = 0
  // so the sheen awakens organically right where the pen finished closing the 'A'!
  const SHIMMER_START_OFFSET = -0.12;
  // Reaches full 1.0 brightness right as the first climb crests the orange top apex (~420ms)!
  const SHIMMER_FADEIN_MS = 420;
  const HOLD_BLEND_MS = 560;
  const RETRACT_DURATION_MS = 980;
  // Target shimmer peak phase for dissolve handoff: just 4% clockwise past the top apex
  // so the live shimmer sits directly over the peeling comet head with ZERO dual-spot jump!
  const apexFrac = data.logoApexDist / Math.max(1, data.logoChain.totalLen);
  const HANDOFF_PEAK_FRAC = (apexFrac + 0.04) % 1;

  if (tauriEvent) {
    await tauriEvent.listen("agy-ready", () => {
      agyReady = true;
    });
  } else if (debugFreeze === null) {
    setTimeout(() => {
      agyReady = true;
    }, 6400);
  }

  function triggerDissolve(nowMs, skipped = false) {
    if (phase === "DISSOLVE" || phase === "DONE") return;
    phase = "DISSOLVE";
    wasSkipped = skipped;
    dissolveStartMs = nowMs;
    dissolveDurationMs = skipped ? T.skipDuration : T.dissolveDuration;
    dissolveFrom = { ...lastHoldVisual };
    safeInvoke("begin_dissolve");
  }

  /**
   * Schedule a phase-locked handoff at the exact next moment the cruising shimmer
   * reaches HANDOFF_PEAK_FRAC at steady 1.0x cruise tempo (zero abrupt speed jump!).
   */
  function schedulePhaseLockedExit(holdElapsedMs) {
    const curPeak =
      (((holdElapsedMs / SHIMMER_PERIOD_MS + SHIMMER_START_OFFSET + 0.12) % 1) + 1) % 1;
    let remFrac = ((HANDOFF_PEAK_FRAC - curPeak) % 1 + 1) % 1;
    // If we are within 1% past or right on top of the apex, hand off immediately without an extra loop
    if (remFrac > 0.985) remFrac = 0;
    exitTargetHoldMs = holdElapsedMs + remFrac * SHIMMER_PERIOD_MS;
    phase = "EXIT_APPROACH";
  }

  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && cfg.allow_esc_skip) {
      triggerDissolve(performance.now(), true);
    }
  });
  window.addEventListener("dblclick", () => {
    if (cfg.allow_esc_skip) {
      triggerDissolve(performance.now(), true);
    }
  });

  // ============================================================================
  // Vector Drawing Helpers (reusable on BOTH 2x SSAA strokeLayer & low-res bloomSrc!)
  // ============================================================================
  function prepareVectorContext(layer) {
    const g = layer.ctx;
    const lw = layer.canvas.width;
    const lh = layer.canvas.height;
    const sx = lw / Math.max(1, physW);
    const sy = lh / Math.max(1, physH);
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, lw, lh);
    g.setTransform(
      viewScale * sx,
      0,
      0,
      viewScale * sy,
      viewOffsetX * sx,
      viewOffsetY * sy
    );
    g.lineCap = "round";
    g.lineJoin = "round";
    return g;
  }

  function strokeClean(g, style, width, alpha = 1.0) {
    if (alpha <= 0.002) return;
    g.strokeStyle = style;
    g.lineWidth = width;
    g.globalAlpha = alpha;
    g.stroke();
    g.globalAlpha = 1.0;
  }

  function drawWelcomeOn(g, grads, drawProg, retractProg, widthMul = 1.0) {
    const headGlobal = data.welcomeTotalLen * clamp01(drawProg);
    const tailGlobal = data.welcomeTotalLen * clamp01(retractProg);
    if (headGlobal - tailGlobal <= 0.2) return;

    let offset = 0;
    for (const ch of data.welcomeChains) {
      const localTail = Math.max(0, Math.min(ch.totalLen, tailGlobal - offset));
      const localHead = Math.max(0, Math.min(ch.totalLen, headGlobal - offset));
      if (localHead - localTail > 0.2) {
        if (traceBezierSlice(g, ch, localTail, localHead)) {
          strokeClean(g, grads.textGrad, 6.9 * widthMul, 1.0);
        }
      }
      offset += ch.totalLen;
    }
  }

  function drawSeamlessRibbonOn(g, grads, tailDist, headDist, alphaMul = 1.0, widthMul = 1.0) {
    if (headDist - tailDist <= 0.2) return;
    const dAnestisEnd = data.lenAnestis;
    const dBridgeEnd = data.lenAnestisPlusBridge;
    const joinOverlap = 1.6;

    // Zone 0: "Anestis"
    const z0S = tailDist;
    const z0E = Math.min(headDist, dAnestisEnd);
    if (z0E - z0S > 0.2) {
      if (traceBezierSlice(g, data.anestisChain, z0S, z0E)) {
        strokeClean(g, grads.textGrad, 6.9 * widthMul, alphaMul);
      }
    }

    // Zone 1: G1-tangent clockwise bridge
    if (headDist > dAnestisEnd && tailDist < dBridgeEnd - 0.2) {
      const z1S = Math.max(0, tailDist - dAnestisEnd);
      const z1E = Math.min(data.bridgeChain.totalLen, headDist - dAnestisEnd);
      if (z1E - z1S > 0.2) {
        // Only apply overlap at start of bridge when Zone 0 is still connected
        const startAdj = z1S <= 0.01 ? 0 : z1S;
        if (traceBezierSlice(g, data.bridgeChain, startAdj, z1E)) {
          strokeClean(g, grads.bridgeGrad, 6.9 * widthMul, alphaMul);
        }
      }
    }

    // Zone 2: Official Antigravity 'A' Logo
    if (headDist > dBridgeEnd) {
      const z2S = Math.max(0, tailDist - dBridgeEnd);
      const z2E = Math.min(data.logoChain.totalLen, headDist - dBridgeEnd);
      if (z2E - z2S > 0.2) {
        const startAdj = z2S <= 0.01 && tailDist < dBridgeEnd ? 0 : Math.max(0, z2S - joinOverlap);
        if (traceBezierSlice(g, data.logoChain, startAdj, z2E)) {
          strokeClean(g, grads.logoGrad, 7.1 * widthMul, alphaMul);
        }
      }
    }
  }

  function drawAccentsOn(g, grads, elapsedMs, widthMul = 1.0) {
    const aIn = easeOutCubic(clamp01((elapsedMs - (T.anestisStart + 240 / speed)) / (200 / speed)));
    const aOut = easeInCubic(clamp01((elapsedMs - (T.morphTailStart + 30 / speed)) / (220 / speed)));
    if (aIn > aOut) {
      const l = data.aBarChain.totalLen;
      if (traceBezierSlice(g, data.aBarChain, l * aOut, l * aIn)) {
        strokeClean(g, grads.textGrad, 6.0 * widthMul, 1.0);
      }
    }

    const tIn = easeOutCubic(clamp01((elapsedMs - (T.anestisStart + 900 / speed)) / (190 / speed)));
    const tOut = easeInCubic(clamp01((elapsedMs - (T.morphTailStart + 300 / speed)) / (220 / speed)));
    if (tIn > tOut) {
      const l = data.tBarChain.totalLen;
      if (traceBezierSlice(g, data.tBarChain, l * tOut, l * tIn)) {
        strokeClean(g, grads.textGrad, 6.0 * widthMul, 1.0);
      }
    }

    const dotIn = easeOutCubic(clamp01((elapsedMs - (T.anestisStart + 1050 / speed)) / (160 / speed)));
    const dotOut = easeInCubic(clamp01((elapsedMs - (T.morphTailStart + 360 / speed)) / (200 / speed)));
    const dotAlpha = dotIn * (1 - dotOut);
    if (dotAlpha > 0.01) {
      const [dx, dy] = data.iDotPos;
      const r = 4.2 * widthMul * (0.45 + 0.55 * dotIn);
      g.save();
      g.fillStyle = "#6c86ff";
      g.globalAlpha = dotAlpha;
      g.beginPath();
      g.arc(dx, dy, r, 0, Math.PI * 2);
      g.fill();
      g.restore();
    }
  }

  function drawLogoOn(
    g,
    grads,
    alphaMul,
    scaleFactor,
    shimmerCycle = -1,
    widthMul = 1.0,
    shimmerIntensity = 1.0
  ) {
    if (alphaMul <= 0.002) return;
    const [lx, ly] = data.logoCenter;
    g.save();
    g.translate(lx, ly);
    g.scale(scaleFactor, scaleFactor);
    g.translate(-lx, -ly);

    if (traceWholeChain(g, data.logoChain, true)) {
      strokeClean(g, grads.logoGrad, 7.1 * widthMul, alphaMul);
    }

    const effShimmer = clamp01(shimmerIntensity);
    if (shimmerCycle >= 0 && effShimmer > 0.002) {
      // Arc-length-parameterized seamless traveling light pulse (wraps cleanly modulo totalLen
      // and splits into short micro-slices so 180° hairpin turns at both feet NEVER flip or flash!)
      const total = data.logoChain.totalLen;
      const pulseLen = total * 0.24;
      const normCycle = ((shimmerCycle % 1) + 1) % 1;
      const pulseStart = normCycle * total;
      const slices = 16;
      const step = pulseLen / slices;

      const bell = (u) => {
        const s = Math.sin(clamp01(u) * Math.PI);
        return s * s * 0.72 * alphaMul * effShimmer;
      };

      const drawMicroSlice = (d0, d1, a0, a1) => {
        if (d1 - d0 < 0.3 || (a0 < 0.004 && a1 < 0.004)) return;
        const p0 = pointOnChain(data.logoChain, d0);
        const p1 = pointOnChain(data.logoChain, d1);
        const sg = g.createLinearGradient(p0[0], p0[1], p1[0], p1[1]);
        sg.addColorStop(0, `rgba(255,255,255,${a0.toFixed(4)})`);
        sg.addColorStop(1, `rgba(255,255,255,${a1.toFixed(4)})`);
        if (traceBezierSlice(g, data.logoChain, d0, d1)) {
          g.save();
          g.lineCap = "butt";
          g.lineJoin = "round";
          g.strokeStyle = sg;
          g.lineWidth = 7.2 * widthMul;
          g.globalAlpha = 1.0;
          g.stroke();
          g.restore();
        }
      };

      for (let i = 0; i < slices; i++) {
        const u0 = i / slices;
        const u1 = (i + 1) / slices;
        const a0 = bell(u0);
        const a1 = bell(u1);
        const raw0 = pulseStart + i * step;
        const raw1 = raw0 + step;
        const w0 = ((raw0 % total) + total) % total;
        const w1 = ((raw1 % total) + total) % total;
        if (w1 > w0) {
          drawMicroSlice(w0, w1, a0, a1);
        } else {
          // Smoothly wrap across the closed-loop seam (total -> 0) without any jump!
          const firstLen = total - w0;
          const frac = firstLen / Math.max(0.001, step);
          const aMid = a0 + (a1 - a0) * frac;
          drawMicroSlice(w0, total, a0, aMid);
          drawMicroSlice(0, w1, aMid, a1);
        }
      }
    }

    g.restore();
  }

  /**
   * Single-stroke retract ("一笔收光"): peels the Logo clockwise from the top apex around
   * the entire 'A' contour and zips smoothly up the left outer leg back into the top apex,
   * where the neon light concentrates into a velvety defocusing ember and gently extinguishes.
   */
  function drawLogoRetractOn(
    g,
    grads,
    retractProg,
    strokeAlpha,
    cometStrength,
    emberAlpha,
    emberRadius,
    emberLiftY,
    carryShimmerCycle,
    carryShimmerAlpha,
    widthMul = 1.0
  ) {
    const total = data.logoChain.totalLen;
    const apex = data.logoApexDist;
    const r = clamp01(retractProg);
    const rawStart = apex + total * r;
    const rawEnd = apex + total;
    const remainLen = rawEnd - rawStart;

    // 1. Remaining unbroken Logo contour (tapers subtly only in final 14% as energy gathers at apex)
    const tipTaper = r > 0.86 ? 1 - 0.28 * ((r - 0.86) / 0.14) : 1.0;
    const baseWidth = 7.1 * tipTaper * widthMul;
    if (remainLen > 0.4 && strokeAlpha > 0.002) {
      if (traceWrappedChainSlice(g, data.logoChain, rawStart, rawEnd)) {
        strokeClean(g, grads.logoGrad, baseWidth, strokeAlpha);
      }

      // 2. Carry forward the live cruising shimmer during the first ~180ms so frame 0 has ZERO pop!
      if (carryShimmerCycle >= 0 && carryShimmerAlpha > 0.003) {
        const pulseLen = total * 0.24;
        const normCycle = ((carryShimmerCycle % 1) + 1) % 1;
        const pStart = normCycle * total;
        const slices = 14;
        const step = pulseLen / slices;

        const drawCarrySeg = (s0, s1, a0, a1) => {
          // Clip carry shimmer to the remaining [rawStart, rawEnd] interval (handling wrap)
          const checkOverlap = (shift) => {
            const c0 = Math.max(s0 + shift, rawStart);
            const c1 = Math.min(s1 + shift, rawEnd);
            if (c1 - c0 < 0.3) return;
            const f0 = (c0 - (s0 + shift)) / Math.max(0.001, s1 - s0);
            const f1 = (c1 - (s0 + shift)) / Math.max(0.001, s1 - s0);
            const ca0 = a0 + (a1 - a0) * f0;
            const ca1 = a0 + (a1 - a0) * f1;
            if (ca0 < 0.004 && ca1 < 0.004) return;
            const d0 = ((c0 % total) + total) % total;
            const d1 = ((c1 % total) + total) % total;
            const p0 = pointOnChain(data.logoChain, d0);
            const p1 = pointOnChain(data.logoChain, d1);
            const sg = g.createLinearGradient(p0[0], p0[1], p1[0], p1[1]);
            sg.addColorStop(0, `rgba(255,255,255,${ca0.toFixed(4)})`);
            sg.addColorStop(1, `rgba(255,255,255,${ca1.toFixed(4)})`);
            if (traceWrappedChainSlice(g, data.logoChain, c0, c1)) {
              g.save();
              g.lineCap = "butt";
              g.lineJoin = "round";
              g.strokeStyle = sg;
              g.lineWidth = baseWidth * 1.015;
              g.globalAlpha = 1.0;
              g.stroke();
              g.restore();
            }
          };
          checkOverlap(0);
          checkOverlap(total);
        };

        for (let i = 0; i < slices; i++) {
          const u0 = i / slices;
          const u1 = (i + 1) / slices;
          const s0 = Math.sin(u0 * Math.PI);
          const s1 = Math.sin(u1 * Math.PI);
          const a0 = s0 * s0 * 0.72 * strokeAlpha * carryShimmerAlpha;
          const a1 = s1 * s1 * 0.72 * strokeAlpha * carryShimmerAlpha;
          drawCarrySeg(pStart + i * step, pStart + (i + 1) * step, a0, a1);
        }
      }

      // 3. Luminous trailing comet head at the peeling tail (bends smoothly around both hairpin feet!)
      if (cometStrength > 0.003 && remainLen > 1.2) {
        const cometLen = Math.min(remainLen, total * 0.19);
        const slices = 12;
        const step = cometLen / slices;
        const cometProfile = (u) => {
          // Soft bright crest near the peeling tip, velvety exponential tail behind it
          const rise = clamp01(u / 0.14);
          const tail = Math.pow(1 - clamp01((u - 0.14) / 0.86), 1.85);
          return (u < 0.14 ? 0.55 + 0.45 * rise : tail) * 0.88 * strokeAlpha * cometStrength;
        };

        for (let i = 0; i < slices; i++) {
          const u0 = i / slices;
          const u1 = (i + 1) / slices;
          const a0 = cometProfile(u0);
          const a1 = cometProfile(u1);
          if (a0 < 0.004 && a1 < 0.004) continue;
          const c0 = rawStart + i * step;
          const c1 = c0 + step;
          const d0 = ((c0 % total) + total) % total;
          const d1 = ((c1 % total) + total) % total;
          const p0 = pointOnChain(data.logoChain, d0);
          const p1 = pointOnChain(data.logoChain, d1);
          const sg = g.createLinearGradient(p0[0], p0[1], p1[0], p1[1]);
          sg.addColorStop(0, `rgba(255,248,236,${a0.toFixed(4)})`);
          sg.addColorStop(1, `rgba(255,248,236,${a1.toFixed(4)})`);
          if (traceWrappedChainSlice(g, data.logoChain, c0, c1)) {
            g.save();
            g.lineCap = i === 0 ? "round" : "butt";
            g.lineJoin = "round";
            g.strokeStyle = sg;
            g.lineWidth = baseWidth * 1.03;
            g.globalAlpha = 1.0;
            g.stroke();
            g.restore();
          }
        }
      }
    }

    // 4. Soft optical apex ember — catches the final converged light at the top apex & softly defocuses away
    if (emberAlpha > 0.003 && emberRadius > 0.5) {
      const [ax, ay] = data.logoApexPos;
      const ex = ax;
      const ey = ay - emberLiftY;
      const rad = emberRadius * widthMul;
      const orb = g.createRadialGradient(ex, ey, 0, ex, ey, rad);
      orb.addColorStop(0.0, `rgba(255, 250, 240, ${(0.82 * emberAlpha).toFixed(4)})`);
      orb.addColorStop(0.24, `rgba(255, 188, 114, ${(0.56 * emberAlpha).toFixed(4)})`);
      orb.addColorStop(0.58, `rgba(255, 118, 78, ${(0.2 * emberAlpha).toFixed(4)})`);
      orb.addColorStop(1.0, "rgba(255, 100, 72, 0)");
      g.save();
      g.fillStyle = orb;
      g.beginPath();
      g.arc(ex, ey, rad, 0, Math.PI * 2);
      g.fill();
      g.restore();
    }
  }

  // ============================================================================
  // Uniform Isotropic Low-Res Gaussian Bloom (ZERO beading, ZERO Moire, <0.25ms!)
  // ============================================================================
  function renderUniformBloom() {
    // Pass 1: Tight smooth Gaussian halo on 288px-tall buffer (100% uniform along every slope!)
    const bt = bloomTight.ctx;
    bt.setTransform(1, 0, 0, 1, 0, 0);
    bt.clearRect(0, 0, bloomTight.canvas.width, bloomTight.canvas.height);
    bt.filter = "blur(4.5px)";
    bt.drawImage(bloomSrc.canvas, 0, 0, bloomTight.canvas.width, bloomTight.canvas.height);
    bt.filter = "none";

    // Pass 2: Wide silky outer aura from ALREADY-blurred bloomTight (guaranteed zero aliasing!)
    const bw = bloomWide.ctx;
    bw.setTransform(1, 0, 0, 1, 0, 0);
    bw.clearRect(0, 0, bloomWide.canvas.width, bloomWide.canvas.height);
    bw.filter = "blur(7px)";
    bw.drawImage(bloomTight.canvas, 0, 0, bloomWide.canvas.width, bloomWide.canvas.height);
    bw.filter = "none";
  }

  function composeToScreen(
    bgAlpha,
    ambientIntensity,
    ambientScale,
    bloomStrength = 1.0,
    winScale = 1.0,
    winOffsetY = 0.0
  ) {
    const ctx = mainCtx;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, physW, physH);

    // Apply Windows 11 Fluent entrance transform (scale 0.955->1.0, gentle upward glide)
    const isWindowAnimating = Math.abs(winScale - 1.0) > 0.0005 || Math.abs(winOffsetY) > 0.05;
    const baseRadius = Number.isFinite(cfg.corner_radius) ? Math.max(0, cfg.corner_radius) : 8;
    const cornerR = cfg.maximized ? 0 : Math.round(baseRadius * dpr);

    ctx.save();
    if (isWindowAnimating) {
      ctx.translate(physW * 0.5, physH * 0.5 + winOffsetY * dpr);
      ctx.scale(winScale, winScale);
      ctx.translate(-physW * 0.5, -physH * 0.5);
    }

    // 1. Deep dark obsidian backdrop with exact Windows 11 8px rounded corners
    if (bgAlpha > 0.002) {
      ctx.save();
      ctx.globalAlpha = clamp01(bgAlpha);
      const cx = physW * 0.5;
      const cy = physH * 0.48;
      const rad = Math.max(physW, physH) * 0.72;
      const bg = ctx.createRadialGradient(cx, cy, 0, cx, cy, rad);
      bg.addColorStop(0.0, "#10141f");
      bg.addColorStop(0.55, "#0a0d14");
      bg.addColorStop(1.0, "#07090f");
      ctx.fillStyle = bg;

      ctx.beginPath();
      if (cornerR > 0 && typeof ctx.roundRect === "function") {
        ctx.roundRect(0, 0, physW, physH, cornerR);
      } else {
        ctx.rect(0, 0, physW, physH);
      }
      ctx.fill();

      // Subtle native-style dark-glass 1px inner border rim (inset 0.5px for razor-sharp edges)
      if (!cfg.maximized) {
        const half = Math.max(0.5, dpr * 0.5);
        ctx.beginPath();
        if (cornerR > 0 && typeof ctx.roundRect === "function") {
          ctx.roundRect(half, half, physW - half * 2, physH - half * 2, Math.max(0, cornerR - half));
        } else {
          ctx.rect(half, half, physW - half * 2, physH - half * 2);
        }
        ctx.strokeStyle = "rgba(255, 255, 255, 0.075)";
        ctx.lineWidth = Math.max(1, dpr);
        ctx.stroke();
      }
      ctx.restore();
    }

    // 2. Soft centered ambient glow behind Logo
    if (ambientIntensity > 0.003) {
      ctx.save();
      const lx = viewOffsetX + data.logoCenter[0] * viewScale;
      const ly = viewOffsetY + data.logoCenter[1] * viewScale;
      const r = 215 * ambientScale * viewScale;
      const aura = ctx.createRadialGradient(lx, ly, 4 * viewScale, lx, ly, r);
      aura.addColorStop(0.0, `rgba(92, 140, 255, ${(0.2 * ambientIntensity).toFixed(4)})`);
      aura.addColorStop(0.4, `rgba(255, 146, 76, ${(0.095 * ambientIntensity).toFixed(4)})`);
      aura.addColorStop(0.7, `rgba(124, 92, 255, ${(0.04 * ambientIntensity).toFixed(4)})`);
      aura.addColorStop(1.0, "rgba(0, 0, 0, 0)");
      ctx.fillStyle = aura;
      ctx.beginPath();
      ctx.arc(lx, ly, r, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    // 3. Uniform isotropic optical bloom (zero beading, zero rings!)
    if (bloomStrength > 0.003) {
      renderUniformBloom();
      ctx.save();
      ctx.globalCompositeOperation = "lighter";
      ctx.imageSmoothingEnabled = true;
      ctx.imageSmoothingQuality = "high";

      ctx.globalAlpha = 0.42 * bloomStrength;
      ctx.drawImage(bloomWide.canvas, 0, 0, physW, physH);

      ctx.globalAlpha = 0.56 * bloomStrength;
      ctx.drawImage(bloomTight.canvas, 0, 0, physW, physH);

      ctx.restore();
    }

    // 4. Downsample 2x SSAA analytic Bezier strokes onto native-DPR screen -> 16x SSAA smooth edges!
    ctx.save();
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    ctx.globalAlpha = 1.0;
    ctx.drawImage(strokeLayer.canvas, 0, 0, physW, physH);
    ctx.restore();

    ctx.restore();
  }

  // ============================================================================
  // Phase Renderers (draw identical analytic vectors into 2x SSAA + bloomSrc)
  // ============================================================================
  function renderIntroFrame(elapsedMs) {
    // Smooth Windows 11 Fluent open animation right from opacity=0 (eliminates sudden snap!)
    const openT = clamp01(elapsedMs / T.openAnimMs);
    const openEase = easeOutQuart(openT);
    const bgAlpha = openEase;
    const winScale = 0.955 + 0.045 * openEase;
    const winOffsetY = 9.0 * (1.0 - openEase);

    const morphProgress = clamp01((elapsedMs - T.morphStart) / (T.morphEnd - T.morphStart));
    const ambientIntensity = 0.14 * openEase + 0.52 * easeInOutCubic(morphProgress);

    const gStroke = prepareVectorContext(strokeLayer);
    const gBloom = prepareVectorContext(bloomSrc);

    const drawBoth = (fn) => {
      fn(gStroke, strokeGrads, 1.0);
      fn(gBloom, bloomGrads, 1.18);
    };

    if (!useBespokeCalligraphy) {
      const textIn = easeOutCubic(clamp01((elapsedMs - 340 / speed) / (1050 / speed)));
      const textOut = easeInOutCubic(clamp01((elapsedMs - T.retractWelcomeStart) / (800 / speed)));
      const ta = textIn * (1 - textOut);
      const lp = easeInOutCubic(morphProgress);

      drawBoth((g, grads, wMul) => {
        if (ta > 0.01) {
          g.save();
          g.globalAlpha = ta;
          g.font = '400 84px "Segoe Script", "Brush Script MT", cursive';
          g.textAlign = "center";
          g.textBaseline = "alphabetic";
          g.fillStyle = grads.textGrad;
          g.fillText(cfg.greeting || "Welcome Anestis", 600, 388);
          g.restore();
        }
        if (lp > 0.002 && traceBezierSlice(g, data.logoChain, 0, data.logoChain.totalLen * lp)) {
          strokeClean(g, grads.logoGrad, 7.1 * wMul, 1.0);
        }
      });

      composeToScreen(
        bgAlpha,
        ambientIntensity,
        0.9 + 0.1 * morphProgress,
        0.95,
        winScale,
        winOffsetY
      );
      return;
    }

    const wDraw = easeInOutCubic(
      clamp01((elapsedMs - T.welcomeStart) / (T.welcomeEnd - T.welcomeStart))
    );
    const wRetract = easeInOutCubic(
      clamp01((elapsedMs - T.retractWelcomeStart) / (T.retractWelcomeEnd - T.retractWelcomeStart))
    );

    let head = 0;
    let tail = 0;
    if (elapsedMs >= T.anestisStart && elapsedMs < T.morphStart) {
      const p = easeInOutCubic(
        clamp01((elapsedMs - T.anestisStart) / (T.anestisEnd - T.anestisStart))
      );
      head = data.lenAnestis * p;
      tail = 0;
    } else if (elapsedMs >= T.morphStart) {
      const mh = clamp01((elapsedMs - T.morphStart) / (T.morphEnd - T.morphStart));
      const mt = clamp01((elapsedMs - T.morphTailStart) / (T.morphTailEnd - T.morphTailStart));
      head = data.lenAnestis + (data.lenRibbonFull - data.lenAnestis) * easeInOutCubic(mh);
      tail = data.lenAnestisPlusBridge * easeInOutCubic(mt);
    }

    drawBoth((g, grads, wMul) => {
      drawWelcomeOn(g, grads, wDraw, wRetract, wMul);
      drawSeamlessRibbonOn(g, grads, tail, head, 1.0, wMul);
      drawAccentsOn(g, grads, elapsedMs, wMul);
    });

    composeToScreen(
      bgAlpha,
      ambientIntensity,
      0.9 + 0.1 * morphProgress,
      0.95,
      winScale,
      winOffsetY
    );
  }

  function renderHoldFrame(holdElapsedMs) {
    // C1-continuous transition from INTRO end (ambient=0.66, scale=1.00, bloom=0.95, shimmer=0.00):
    // both shimmer sheen and ambient breathing fade in smoothly with ZERO 1-frame pop!
    const holdBlend = easeInOutCubic(clamp01(holdElapsedMs / HOLD_BLEND_MS));
    const shimmerIn = easeInOutCubic(clamp01(holdElapsedMs / SHIMMER_FADEIN_MS));
    // Cosine wave starts at 0 with zero slope -> seamless breathing entry
    const breathWave = 0.5 - 0.5 * Math.cos(holdElapsedMs * 0.0036);
    const shimmer = ((holdElapsedMs / SHIMMER_PERIOD_MS + SHIMMER_START_OFFSET) % 1 + 1) % 1;

    const ambientIntensity = 0.66 + holdBlend * (-0.06 + 0.26 * breathWave);
    const ambientScale = 1.0 + holdBlend * (-0.04 + 0.12 * breathWave);
    const bloomStrength = 0.95 + holdBlend * (0.04 + 0.18 * breathWave);

    lastHoldVisual = {
      ambientIntensity,
      ambientScale,
      bloomStrength,
      shimmerCycle: shimmer,
      shimmerIntensity: shimmerIn,
    };

    const gStroke = prepareVectorContext(strokeLayer);
    const gBloom = prepareVectorContext(bloomSrc);

    drawLogoOn(gStroke, strokeGrads, 1.0, 1.0, shimmer, 1.0, shimmerIn);
    drawLogoOn(gBloom, bloomGrads, 1.0, 1.0, shimmer, 1.18, shimmerIn);

    composeToScreen(1.0, ambientIntensity, ambientScale, bloomStrength);
  }

  function renderDissolveFrame(dissolveElapsedMs) {
    const p = clamp01(dissolveElapsedMs / dissolveDurationMs);

    const gStroke = prepareVectorContext(strokeLayer);
    const gBloom = prepareVectorContext(bloomSrc);

    if (wasSkipped) {
      // Quick skip: clean fast retract + soft backdrop fade
      const r = easeInOutCubic(clamp01(p / 0.85));
      const fade = easeOutCubic(p);
      drawLogoRetractOn(gStroke, strokeGrads, r, 1 - fade, 0.7 * (1 - fade), 0, 0, 0, -1, 0, 1.0);
      drawLogoRetractOn(gBloom, bloomGrads, r, 1 - fade, 0.7 * (1 - fade), 0, 0, 0, -1, 0, 1.18);
      composeToScreen(
        1 - fade,
        dissolveFrom.ambientIntensity * (1 - fade),
        dissolveFrom.ambientScale,
        dissolveFrom.bloomStrength * (1 - fade)
      );
    } else {
      // Pure single-stroke light-pen retract ("一笔收光"), phase-locked & velocity-matched!
      // 0..980ms: unhurried clockwise retract starting at EXACT shimmer cruise velocity (m0 = 980/1650)
      // 0..190ms: live cruising shimmer cross-fades cleanly into the superimposed peeling comet head
      // 860..1260ms: converged light blooms into a soft bokeh apex ember & gently lifts away
      // 360..1180ms: obsidian backdrop glides smoothly transparent to reveal Antigravity UI
      const retractT = clamp01(dissolveElapsedMs / RETRACT_DURATION_MS);
      const entrySlope = RETRACT_DURATION_MS / SHIMMER_PERIOD_MS; // exact 1.0x cruise tempo match!
      const retractProg = cubicHermite(retractT, entrySlope, 0.22);

      // Carry the cruising shimmer smoothly forward at the same pace while cross-fading into the comet
      const carryShimmerAlpha =
        dissolveFrom.shimmerCycle >= 0
          ? dissolveFrom.shimmerIntensity * (1 - easeInOutCubic(clamp01(dissolveElapsedMs / 200)))
          : 0;
      const carryShimmerCycle =
        dissolveFrom.shimmerCycle >= 0
          ? (dissolveFrom.shimmerCycle + dissolveElapsedMs / SHIMMER_PERIOD_MS) % 1
          : -1;

      // Peeling tail comet rises smoothly in lockstep as the cruising shimmer hands off to it
      const cometIn = easeInOutCubic(clamp01(dissolveElapsedMs / 180));
      const cometOut = 1 - easeInCubic(clamp01((retractT - 0.86) / 0.14));
      const cometStrength = cometIn * cometOut;

      // Stroke fades out smoothly only at the very final 8% of retract so it melts into the apex ember
      const strokeAlpha = 1 - easeInCubic(clamp01((retractT - 0.92) / 0.08));

      // Velvety optical apex ember catches the converged light right at arrival, gently lifts & defocuses
      const emberIn = easeOutCubic(clamp01((dissolveElapsedMs - 855) / 125));
      const emberOutT = clamp01((dissolveElapsedMs - 965) / 295);
      const emberOut = 1 - easeOutQuart(emberOutT);
      const emberAlpha = emberIn * emberOut;
      const emberRadius = 15 + 32 * easeOutCubic(emberOutT);
      const emberLiftY = 11 * easeOutCubic(emberOutT);

      // Backdrop fades smoothly once retract is gracefully underway
      const bgFade = easeInOutCubic(clamp01((dissolveElapsedMs - 340) / 840));
      const ambientFade = easeOutCubic(clamp01((dissolveElapsedMs - 180) / 960));
      const bloomFade = easeOutCubic(clamp01((dissolveElapsedMs - 880) / 380));

      drawLogoRetractOn(
        gStroke,
        strokeGrads,
        retractProg,
        strokeAlpha,
        cometStrength,
        emberAlpha * 0.72,
        emberRadius * 0.85,
        emberLiftY,
        carryShimmerCycle,
        carryShimmerAlpha,
        1.0
      );
      drawLogoRetractOn(
        gBloom,
        bloomGrads,
        retractProg,
        strokeAlpha,
        cometStrength,
        emberAlpha * 1.18,
        emberRadius * 1.35,
        emberLiftY,
        carryShimmerCycle,
        carryShimmerAlpha,
        1.22
      );

      composeToScreen(
        1.0 - bgFade,
        dissolveFrom.ambientIntensity * (1.0 - ambientFade),
        dissolveFrom.ambientScale + 0.08 * ambientFade,
        dissolveFrom.bloomStrength * (1.0 - bloomFade)
      );
    }

    if (p >= 1) {
      phase = "DONE";
      mainCtx.setTransform(1, 0, 0, 1, 0, 0);
      mainCtx.clearRect(0, 0, physW, physH);
      safeInvoke("finish_splash", { skipped: wasSkipped });
    }
  }

  if (debugFreeze !== null) {
    const drawFrozen = () => {
      if (debugFreeze === "hold") {
        renderHoldFrame(650);
      } else if (debugFreeze.startsWith("hold:")) {
        renderHoldFrame(Number(debugFreeze.slice(5)) || 0);
      } else if (debugFreeze === "dissolve") {
        // Evaluate right at the exact phase-locked handoff moment (peakFrac = HANDOFF_PEAK_FRAC)
        const handoffHoldMs = HANDOFF_PEAK_FRAC * SHIMMER_PERIOD_MS + SHIMMER_PERIOD_MS;
        renderHoldFrame(handoffHoldMs);
        dissolveFrom = { ...lastHoldVisual };
        renderDissolveFrame(320);
      } else if (debugFreeze.startsWith("dissolve:")) {
        const handoffHoldMs = HANDOFF_PEAK_FRAC * SHIMMER_PERIOD_MS + SHIMMER_PERIOD_MS;
        renderHoldFrame(handoffHoldMs);
        dissolveFrom = { ...lastHoldVisual };
        renderDissolveFrame(Number(debugFreeze.slice(9)) || 0);
      } else if (debugFreeze === "handoff_pre") {
        const handoffHoldMs = HANDOFF_PEAK_FRAC * SHIMMER_PERIOD_MS + SHIMMER_PERIOD_MS;
        renderHoldFrame(handoffHoldMs);
      } else if (debugFreeze === "join") {
        renderIntroFrame(4520);
      } else if (debugFreeze === "almost") {
        renderIntroFrame(4920);
      } else {
        renderIntroFrame(Number(debugFreeze) || 3220);
      }
    };
    onAfterResize = drawFrozen;
    drawFrozen();
    return;
  }

  let animStartMs = null;
  let lastFrameMs = performance.now();

  function tick(nowMs) {
    const curDpr = window.devicePixelRatio || 1;
    if (
      pendingResize ||
      curDpr !== dpr ||
      Math.round((window.innerWidth || 1200) * curDpr) !== physW ||
      Math.round((window.innerHeight || 720) * curDpr) !== physH
    ) {
      pendingResize = false;
      resize();
    }

    const dtSec = Math.min(0.05, Math.max(0.001, (nowMs - lastFrameMs) / 1000));
    lastFrameMs = nowMs;

    // Wait 1 blank frame so DWM uncloaks right at t=0 of our smooth scale+fade entrance!
    if (!frameReadyNotified) {
      paintedFrames++;
      renderIntroFrame(0);
      if (paintedFrames >= 2) {
        frameReadyNotified = true;
        animStartMs = nowMs;
        safeInvoke("on_splash_frame_ready");
      }
      requestAnimationFrame(tick);
      return;
    }

    const elapsedMs = nowMs - animStartMs;

    if (phase === "INTRO") {
      renderIntroFrame(elapsedMs);
      // Spawn Antigravity.exe ONLY after our Fluent open animation has reached ~98% opaque & full size
      if (!splashVisibleNotified && elapsedMs >= 210) {
        splashVisibleNotified = true;
        safeInvoke("on_splash_visible");
      }
      if (elapsedMs >= T.morphEnd) {
        phase = "HOLD_WAIT_READY";
        holdStartMs = nowMs;
        if (!logoCompleteNotified) {
          logoCompleteNotified = true;
          safeInvoke("on_logo_complete").then((readyNow) => {
            if (readyNow === true) agyReady = true;
          });
        }
      }
    } else if (phase === "HOLD_WAIT_READY") {
      const holdElapsed = nowMs - holdStartMs;
      if (agyReady && holdElapsed >= cfg.min_logo_hold_ms) {
        schedulePhaseLockedExit(holdElapsed);
        if (holdElapsed >= exitTargetHoldMs) {
          renderHoldFrame(exitTargetHoldMs);
          triggerDissolve(holdStartMs + exitTargetHoldMs, false);
          renderDissolveFrame(Math.max(0, nowMs - dissolveStartMs));
        } else {
          renderHoldFrame(holdElapsed);
        }
      } else {
        renderHoldFrame(holdElapsed);
      }
    } else if (phase === "EXIT_APPROACH") {
      const holdElapsed = nowMs - holdStartMs;
      if (holdElapsed >= exitTargetHoldMs) {
        // Sub-frame-accurate handoff at exitTargetHoldMs: zero hesitation, zero phase drift!
        renderHoldFrame(exitTargetHoldMs);
        triggerDissolve(holdStartMs + exitTargetHoldMs, false);
        renderDissolveFrame(Math.max(0, nowMs - dissolveStartMs));
      } else {
        renderHoldFrame(holdElapsed);
      }
    } else if (phase === "DISSOLVE") {
      renderDissolveFrame(nowMs - dissolveStartMs);
    }

    if (phase !== "DONE") {
      requestAnimationFrame(tick);
    }
  }

  requestAnimationFrame(tick);
}

boot();
