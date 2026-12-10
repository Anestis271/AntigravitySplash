/**
 * Pure Cubic Bezier calligraphy & exact Antigravity Logo geometry.
 * Stores BOTH exact analytic Cubic Bezier segments (for zero-facet native bezierCurveTo
 * via de Casteljau subdivision) AND arc-length LUTs for constant-speed animation.
 */

export function evalCubic(p0, c1, c2, p3, t) {
  const mt = 1 - t;
  const mt2 = mt * mt;
  const t2 = t * t;
  const a = mt2 * mt;
  const b = 3 * mt2 * t;
  const c = 3 * mt * t2;
  const d = t2 * t;
  return [
    a * p0[0] + b * c1[0] + c * c2[0] + d * p3[0],
    a * p0[1] + b * c1[1] + c * c2[1] + d * p3[1],
  ];
}

function evalCubicTangent(p0, c1, c2, p3, t) {
  const mt = 1 - t;
  const dx =
    3 * mt * mt * (c1[0] - p0[0]) +
    6 * mt * t * (c2[0] - c1[0]) +
    3 * t * t * (p3[0] - c2[0]);
  const dy =
    3 * mt * mt * (c1[1] - p0[1]) +
    6 * mt * t * (c2[1] - c1[1]) +
    3 * t * t * (p3[1] - c2[1]);
  const len = Math.hypot(dx, dy) || 1;
  return [dx / len, dy / len];
}

/**
 * Exact de Casteljau cubic Bezier sub-curve extraction for [t0, t1] subset of [0, 1].
 * Guarantees mathematically perfect smooth curves with ZERO polygonal faceting!
 */
export function subCubic(p0, c1, c2, p3, t0, t1) {
  const lerp = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];

  // Split at t0 -> keep right half [t0, 1]
  const splitRight = (a, b, c, d, t) => {
    const ab = lerp(a, b, t);
    const bc = lerp(b, c, t);
    const cd = lerp(c, d, t);
    const abc = lerp(ab, bc, t);
    const bcd = lerp(bc, cd, t);
    const abcd = lerp(abc, bcd, t);
    return [abcd, bcd, cd, d];
  };

  // Split at u -> keep left half [0, u]
  const splitLeft = (a, b, c, d, u) => {
    const ab = lerp(a, b, u);
    const bc = lerp(b, c, u);
    const cd = lerp(c, d, u);
    const abc = lerp(ab, bc, u);
    const bcd = lerp(bc, cd, u);
    const abcd = lerp(abc, bcd, u);
    return [a, ab, abc, abcd];
  };

  let seg = [p0, c1, c2, p3];
  if (t0 > 0) {
    seg = splitRight(seg[0], seg[1], seg[2], seg[3], t0);
  }
  if (t1 < 1) {
    const u = t0 < 1 ? (t1 - t0) / (1 - t0) : 1;
    seg = splitLeft(seg[0], seg[1], seg[2], seg[3], Math.max(0, Math.min(1, u)));
  }
  return seg;
}

/**
 * Build an arc-length-indexed analytic Cubic Bezier chain.
 * Each segment stores its exact control points plus a small arc-length -> t lookup table
 * so rendering uses native `ctx.bezierCurveTo(...)` at any fractional [distStart, distEnd].
 */
export function buildBezierChain(segments, samplesPerSeg = 28) {
  const segEntries = [];
  let totalLen = 0;

  for (let s = 0; s < segments.length; s++) {
    const [p0, c1, c2, p3] = segments[s];
    const startDist = totalLen;
    const localCum = new Float32Array(samplesPerSeg + 1);
    let prev = p0;
    localCum[0] = 0;

    for (let i = 1; i <= samplesPerSeg; i++) {
      const t = i / samplesPerSeg;
      const pt = evalCubic(p0, c1, c2, p3, t);
      totalLen += Math.hypot(pt[0] - prev[0], pt[1] - prev[1]);
      localCum[i] = totalLen - startDist;
      prev = pt;
    }

    segEntries.push({
      p0,
      c1,
      c2,
      p3,
      startDist,
      endDist: totalLen,
      len: totalLen - startDist,
      localCum,
      samplesPerSeg,
    });
  }

  return { segs: segEntries, totalLen };
}

/**
 * Convert local distance along a segment into exact Bezier parameter t in [0, 1].
 */
export function segDistToT(seg, localDist) {
  if (localDist <= 0 || seg.len <= 0) return 0;
  if (localDist >= seg.len) return 1;
  const lut = seg.localCum;
  const n = seg.samplesPerSeg;
  let lo = 0;
  let hi = n;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (lut[mid] < localDist) lo = mid + 1;
    else hi = mid;
  }
  if (lo === 0) return 0;
  const d0 = lut[lo - 1];
  const d1 = lut[lo];
  const frac = d1 > d0 ? (localDist - d0) / (d1 - d0) : 0;
  return (lo - 1 + frac) / n;
}

/**
 * Evaluate exact [x, y] at arbitrary distance along a Bezier chain.
 */
export function pointOnChain(chainObj, dist) {
  const segs = chainObj.segs;
  if (segs.length === 0) return [0, 0];
  if (dist <= 0) return segs[0].p0;
  if (dist >= chainObj.totalLen) return segs[segs.length - 1].p3;

  for (let i = 0; i < segs.length; i++) {
    const seg = segs[i];
    if (dist <= seg.endDist || i === segs.length - 1) {
      const t = segDistToT(seg, dist - seg.startDist);
      return evalCubic(seg.p0, seg.c1, seg.c2, seg.p3, t);
    }
  }
  return segs[segs.length - 1].p3;
}

function chain(start, cubics) {
  const segs = [];
  let cur = start;
  for (const [c1x, c1y, c2x, c2y, ex, ey] of cubics) {
    const end = [ex, ey];
    segs.push([cur, [c1x, c1y], [c2x, c2y], end]);
    cur = end;
  }
  return segs;
}

/**
 * Symmetric 8-segment Cubic Bezier definition of the official Antigravity 'A' Logo.
 * Starts & ends at the lower-left outer slope P_entry for exact G1 tangent entry.
 */
export function buildOfficialLogoSegments(cx = 600, cy = 344, scale = 0.94) {
  const map = ([x, y]) => [cx + (x - 127.5) * scale, cy + (y - 127) * scale];
  const rawSegs = [
    [[34, 188], [62, 134], [82, 13], [127.5, 13]],
    [[127.5, 13], [173, 13], [193, 134], [221, 188]],
    [[221, 188], [234, 212], [252, 232], [246, 240]],
    [[246, 240], [240, 247], [224, 236], [204, 214]],
    [[204, 214], [180, 186], [162, 136], [127.5, 136]],
    [[127.5, 136], [93, 136], [75, 186], [51, 214]],
    [[51, 214], [31, 236], [15, 247], [9, 240]],
    [[9, 240], [3, 232], [21, 212], [34, 188]],
  ];
  return rawSegs.map((seg) => seg.map(map));
}

/**
 * Pure minimal Cubic Bezier calligraphy:
 * - "Welcome" is ONE single continuous unbroken pen stroke (using authentic cursive
 *   retracing on W->e, l->c, c->o and a smooth high bridge o->m->e!)
 * - "Anestis" -> Exact G1-Tangent Bridge -> Official Antigravity 'A' Logo is ONE continuous ribbon!
 */
export function buildAllCalligraphyData() {
  // ── 1. "Welcome" — ONE single continuous unbroken stroke! ─────────────────
  // Reverse helper for exact mathematical retracing (zero double-line artifacts!)
  const rev = (p0, c1, c2, p3) => [c2[0], c2[1], c1[0], c1[1], p0[0], p0[1]];

  // Key shared bezier segments for exact calligraphic retracing:
  // Right leg of W (up from valley [287, 396] to top-right [326, 294])
  const wRightUp = [[287, 396], [303, 396], [316, 340], [326, 294]];
  // Upper-left-to-top-right arch of 'c' (from [403, 365] over crown to tip [431, 350])
  const cTopArch = [[403, 365], [406, 346], [422, 340], [431, 350]];
  // Upper-left-to-top-right arch of 'o' (from [442, 366] over crown to [470, 350])
  const oTopArch = [[442, 366], [446, 345], [462, 340], [470, 350]];

  const welcomeSingle = chain([188, 308], [
    // Capital W: left entry -> valley 1 -> center peak -> valley 2 -> right arm up
    [194, 290, 210, 286, 213, 304],
    [217, 332, 217, 396, 232, 396],
    [247, 396, 257, 348, 266, 314],
    [269, 344, 272, 396, 287, 396],
    [wRightUp[1][0], wRightUp[1][1], wRightUp[2][0], wRightUp[2][1], wRightUp[3][0], wRightUp[3][1]],
    // Exact retrace smoothly back down W's right arm to lower curve, gliding directly into 'e'!
    [318, 332, 312, 364, 307, 378],
    [316, 381, 326, 379, 334, 375],

    // 'e' loop -> flowing seamlessly up into tall slender 'l'
    [349, 370, 360, 359, 357, 349],
    [354, 340, 340, 343, 335, 361],
    [330, 381, 339, 396, 355, 396],
    [372, 396, 388, 356, 398, 304],
    // 'l' tall graceful loop
    [401, 288, 396, 280, 390, 284],
    [382, 290, 376, 338, 375, 376],
    [375, 393, 382, 397, 393, 390],

    // 'l' -> 'c' continuous cursive lead-in up the outer-left curve of 'c' to its top-right tip
    [399, 385, 402, 374, cTopArch[0][0], cTopArch[0][1]],
    [cTopArch[1][0], cTopArch[1][1], cTopArch[2][0], cTopArch[2][1], cTopArch[3][0], cTopArch[3][1]],
    // Exact reverse retrace back over 'c' crown -> clean open crescent belly -> exit right
    rev(cTopArch[0], cTopArch[1], cTopArch[2], cTopArch[3]),
    [400, 378, 405, 396, 420, 396],
    [429, 396, 435, 392, 439, 384],

    // 'c' -> 'o' continuous lead-in up the outer-left curve of 'o' to its top-right
    [441, 379, 441, 372, oTopArch[0][0], oTopArch[0][1]],
    [oTopArch[1][0], oTopArch[1][1], oTopArch[2][0], oTopArch[2][1], oTopArch[3][0], oTopArch[3][1]],
    // Exact reverse retrace back over 'o' crown -> pure smooth counter-clockwise oval closing at top-right
    rev(oTopArch[0], oTopArch[1], oTopArch[2], oTopArch[3]),
    [439, 380, 445, 396, 459, 396],
    [471, 396, 478, 382, 477, 364],
    [477, 356, 474, 352, 470, 350],

    // 'o' -> 'm' ONE single silky high bridge directly into the first arch of 'm'!
    [475, 357, 485, 356, 493, 347],
    // 'm' (three airy rhythmically matched cursive arches)
    [491, 362, 488, 382, 486, 395],
    [490, 372, 498, 345, 509, 345],
    [517, 345, 514, 372, 510, 395],
    [514, 372, 523, 345, 534, 345],
    [542, 345, 537, 375, 537, 391],
    // 'm' -> final 'e'
    [537, 397, 548, 396, 560, 384],
    [573, 371, 582, 356, 578, 348],
    [574, 340, 560, 343, 555, 362],
    [550, 382, 559, 396, 574, 396],
    [583, 396, 590, 391, 595, 384],
  ]);

  // ── 2. "Anestis" -> Exact G1-Tangent Bridge -> Official Antigravity 'A' ───
  const anestis = chain([624, 391], [
    [634, 396, 646, 376, 661, 338],
    [672, 310, 682, 286, 688, 284],
    [691, 283, 688, 332, 686, 376],
    [685, 392, 690, 396, 701, 389],
    [711, 382, 718, 360, 722, 346],
    [720, 364, 717, 382, 715, 395],
    [719, 372, 729, 345, 740, 345],
    [748, 345, 744, 375, 744, 391],
    [744, 397, 756, 396, 769, 382],
    [781, 369, 789, 355, 785, 347],
    [781, 340, 768, 343, 763, 361],
    [758, 381, 767, 396, 782, 396],
    [793, 396, 804, 383, 814, 364],
    [820, 352, 824, 344, 827, 346],
    [832, 352, 836, 374, 829, 388],
    [823, 398, 809, 397, 807, 390],
    [806, 385, 815, 394, 829, 395],
    [841, 395, 853, 374, 864, 326],
    [868, 308, 871, 294, 870, 294],
    [868, 294, 861, 346, 860, 382],
    [860, 394, 867, 397, 878, 390],
    [888, 384, 896, 362, 900, 346],
    [898, 364, 895, 382, 896, 391],
    [897, 396, 905, 396, 915, 387],
    [926, 376, 936, 352, 941, 346],
    [946, 352, 951, 374, 944, 388],
    [938, 398, 924, 397, 922, 390],
    [921, 385, 932, 395, 952, 393],
  ]);

  const logoSegs = buildOfficialLogoSegments(600, 344, 0.94);
  const logoStart = logoSegs[0][0];
  const logoTangent = evalCubicTangent(
    logoSegs[0][0],
    logoSegs[0][1],
    logoSegs[0][2],
    logoSegs[0][3],
    0
  );
  const entryHandle = 56;
  const entryC2 = [
    logoStart[0] - logoTangent[0] * entryHandle,
    logoStart[1] - logoTangent[1] * entryHandle,
  ];

  const bridgeStart = anestis[anestis.length - 1][3];
  const bridge = chain(bridgeStart, [
    [976, 391, 1002, 390, 1022, 400],
    [1052, 415, 1064, 450, 1036, 488],
    [1004, 540, 882, 568, 720, 562],
    [574, 556, 460, 534, 456, 488],
    [453, 458, entryC2[0], entryC2[1], logoStart[0], logoStart[1]],
  ]);

  const aBar = chain([642, 355], [[662, 351, 682, 348, 701, 346]]);
  const tBar = chain([846, 326], [[861, 324, 876, 322, 889, 320]]);
  const iDotPos = [905, 319];

  const welcomeChains = [buildBezierChain(welcomeSingle)];

  const anestisChain = buildBezierChain(anestis);
  const bridgeChain = buildBezierChain(bridge);
  const logoChain = buildBezierChain(logoSegs);

  const lenAnestis = anestisChain.totalLen;
  const lenBridge = bridgeChain.totalLen;
  const lenLogo = logoChain.totalLen;
  const logoApexDist = logoChain.segs[0].endDist;
  const logoApexPos = logoChain.segs[0].p3;

  return {
    welcomeChains,
    welcomeTotalLen: welcomeChains[0].totalLen,
    anestisChain,
    bridgeChain,
    logoChain,
    lenAnestis,
    lenAnestisPlusBridge: lenAnestis + lenBridge,
    lenRibbonFull: lenAnestis + lenBridge + lenLogo,
    logoApexDist,
    logoApexPos,
    aBarChain: buildBezierChain(aBar, 12),
    tBarChain: buildBezierChain(tBar, 12),
    iDotPos,
    logoCenter: [600, 344],
  };
}
