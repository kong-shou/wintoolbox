#!/usr/bin/env node
/**
 * WinToolbox theme / animation performance harness (Chrome DevTools Protocol).
 *
 * It attaches to the running WinToolbox WebView2 (launched with
 * WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333) and drives
 * the real UI for scenarios A-D:
 *   A  10 hot switches across classic <-> leafy-mist and light <-> dark
 *   B  rapid round trips across all five pages
 *   C  wallpaper + blur: plugin tabs, health collapse, long log scroll
 *   D  10 s idle on leafy-mist home (process CPU / main-thread task time)
 *
 * Usage (PowerShell, from repo root):
 *   node scripts/theme-perf.mjs --port 9333 --out ../.work/perf --scenarios A,B,C,D --trace
 *
 * Optional node executable env is not used; only built-in Node >= 22 APIs.
 */

import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";

const argv = process.argv.slice(2);
function argValue(flag, fallback = null) {
  const i = argv.indexOf(flag);
  if (i === -1) return fallback;
  return argv[i + 1] ?? fallback;
}
const PORT = Number(argValue("--port", "9333"));
const OUT_DIR = path.resolve(argValue("--out", ".work/perf"));
const SCENARIOS = (argValue("--scenarios", "A,B,C,D") || "")
  .split(",")
  .map((s) => s.trim().toUpperCase())
  .filter(Boolean);
const TRACE = argv.includes("--trace");
const FIXED_FPS = 60;
const SCREENSHOTS = argv.includes("--screenshots");
fs.mkdirSync(OUT_DIR, { recursive: true });

function nowIso() {
  return new Date().toISOString();
}
function round(n, digits = 2) {
  if (!Number.isFinite(n)) return null;
  const f = 10 ** digits;
  return Math.round(n * f) / f;
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

class Cdp {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.nextId = 0;
    this.pending = new Map();
    this.listeners = new Map();
    this.ws = null;
  }
  async open() {
    this.ws = new WebSocket(this.wsUrl);
    this.ws.onmessage = (ev) => {
      const msg = JSON.parse(typeof ev.data === "string" ? ev.data : Buffer.from(ev.data).toString());
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.error.message || "CDP error"} (${msg.error.code})`));
        else resolve(msg.result);
        return;
      }
      if (msg.method) {
        const list = this.listeners.get(msg.method);
        if (list) for (const fn of [...list]) fn(msg.params);
      }
    };
    await new Promise((resolve, reject) => {
      this.ws.onopen = resolve;
      this.ws.onerror = () => reject(new Error("CDP websocket error"));
    });
  }
  close() {
    try {
      this.ws?.close();
    } catch {}
  }
  on(method, fn) {
    if (!this.listeners.has(method)) this.listeners.set(method, new Set());
    this.listeners.get(method).add(fn);
    return () => this.listeners.get(method)?.delete(fn);
  }
  send(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = ++this.nextId;
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  async evaluate(expression, awaitPromise = true) {
    const res = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise,
      returnByValue: true,
      userGesture: true,
    });
    if (res.exceptionDetails) {
      const desc =
        res.exceptionDetails.exception?.description || res.exceptionDetails.text || "evaluation failed";
      throw new Error(desc);
    }
    return res.result?.value;
  }
}

async function connect() {
  let targets = null;
  let lastErr = null;
  for (let i = 0; i < 40; i++) {
    try {
      const r = await fetch(`http://127.0.0.1:${PORT}/json/list`);
      targets = await r.json();
      if (Array.isArray(targets) && targets.some((t) => t.type === "page")) break;
    } catch (e) {
      lastErr = e;
    }
    await sleep(250);
  }
  if (!targets) throw new Error(`No CDP endpoint on ${PORT}: ${lastErr}`);
  const target =
    targets.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost")) ||
    targets.find((t) => t.type === "page");
  if (!target) throw new Error("No page target on CDP endpoint");
  const cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.open();
  await cdp.send("Runtime.enable");
  await cdp.send("Page.enable");
  await cdp.send("Performance.enable");
  return { cdp, target };
}

/* ───────────────────────── UI drivers (real DOM events) ───────────────────────── */

const JS_CLICK_HELPER = `
(() => {
  function visible(el) {
    if (!el) return false;
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && s.display !== "none";
  }
  window.__wtFindByText = function(scope, selector, hints) {
    const root = (scope && document.querySelector(scope)) || document;
    const nodes = [...root.querySelectorAll(selector)].filter(visible);
    const norm = (e) => (e.textContent || "").replace(/\\s+/g, " ").trim();
    for (const hint of hints) {
      let el = nodes.find((e) => norm(e) === hint);
      if (el) return el;
      el = nodes.find((e) => norm(e).includes(hint));
      if (el) return el;
    }
    return null;
  };
  window.__wtClick = function({ testId, scope, selector, hints }) {
    let el = testId ? document.querySelector('[data-testid="' + testId + '"]') : null;
    if (el && !visible(el)) el = null;
    if (!el && hints && hints.length) el = window.__wtFindByText(scope, selector || "button,[role=tab],a", hints);
    if (!el) return { ok: false, why: "not found", testId: testId || "", hints: hints || [] };
    el.scrollIntoView({ block: "nearest", inline: "nearest" });
    el.click();
    return { ok: true, text: (el.textContent || "").replace(/\\s+/g, " ").trim().slice(0, 40) };
  };
  return true;
})()
`;

async function installHelpers(cdp) {
  await cdp.evaluate(JS_CLICK_HELPER);
}

async function click(cdp, spec) {
  const res = await cdp.evaluate(`window.__wtClick(${JSON.stringify(spec)})`);
  if (!res?.ok) {
    throw new Error(`click failed: ${JSON.stringify(spec)} -> ${JSON.stringify(res)}`);
  }
  return res;
}

const safeClick = async (cdp, spec) => {
  try {
    return await click(cdp, spec);
  } catch (e) {
    console.warn("[warn]", e.message);
    return null;
  }
};

async function clickNav(cdp, id) {
  const res = await cdp.evaluate(`(() => {
    const el = document.querySelector('[data-nav-id="${id}"]');
    if (!el) return false;
    el.click();
    return true;
  })()`);
  if (!res) throw new Error(`nav ${id} not found`);
  await sleep(60);
}

async function clickSkin(cdp, skin) {
  const testId = skin === "leafy-mist" ? "skin-leafy-mist" : "skin-classic";
  const hints = skin === "leafy-mist" ? ["晨露工坊", "leafy-mist"] : ["经典", "classic"];
  return click(cdp, { testId, scope: ".content", selector: "button", hints });
}

async function clickTheme(cdp, mode) {
  const testId = `theme-${mode}`;
  const hints =
    mode === "light" ? ["浅色"] : mode === "dark" ? ["深色"] : ["跟随系统"];
  return click(cdp, { testId, scope: ".content", selector: "[role=tab],button", hints });
}

async function clickPluginTab(cdp, tab) {
  const hints = tab === "overview" ? ["概览"] : tab === "config" ? ["配置"] : ["日志"];
  return click(cdp, {
    testId: `plugin-tab-${tab}`,
    scope: ".content",
    selector: "[role=tab],button",
    hints,
  });
}

async function setRangeByLabel(cdp, label, value) {
  const res = await cdp.evaluate(`(() => {
    const el = [...document.querySelectorAll('input[type=range]')].find(x => x.getAttribute('aria-label') === ${JSON.stringify(label)});
    if (!el) return { ok: false };
    el.focus();
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(${Number(value)}));
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    el.blur();
    return { ok: true, value: el.value };
  })()`);
  if (!res?.ok) throw new Error(`range ${label} not found`);
}

async function waitFor(cdp, expr, timeout = 6000, every = 60) {
  const start = Date.now();
  while (Date.now() - start < timeout) {
    if (await cdp.evaluate(`Boolean(${expr})`)) return true;
    await sleep(every);
  }
  return false;
}

async function state(cdp) {
  return cdp.evaluate(`(() => {
    const r = document.documentElement;
    const cs = getComputedStyle(r);
    const bg = r.dataset.bg;
    return {
      skin: r.dataset.skin || null,
      theme: r.dataset.theme || null,
      bg: bg || null,
      ambient: r.dataset.ambient || null,
      nav: document.querySelector('.nav-item.is-active')?.getAttribute('data-nav-id') || null,
      bgBlur: cs.getPropertyValue('--bg-blur').trim(),
      bgScrim: cs.getPropertyValue('--bg-scrim').trim(),
      bgSize: cs.getPropertyValue('--bg-fill-size').trim(),
      backdropSidebar: getComputedStyle(document.querySelector('.sidebar') || document.body).backdropFilter,
      viewport: { w: innerWidth, h: innerHeight, dpr: devicePixelRatio },
      hidden: document.hidden,
      activeTitle: document.querySelector('.content h1, .content .page-title')?.textContent?.trim() || null,
    };
  })()`);
}

/* ───────────────────────── frame + tracing samplers ───────────────────────── */

const START_SAMPLER = `
(() => {
  try { if (window.__wtPerf?.raf) cancelAnimationFrame(window.__wtPerf.raf); } catch {}
  try { window.__wtPerf?.po?.disconnect(); } catch {}
  const p = { active: true, frames: [], longTasks: [], errors: [], start: performance.now() };
  window.__wtPerf = p;
  try {
    p.po = new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        if (e.entryType === "longtask") p.longTasks.push({ start: e.startTime, duration: e.duration, name: e.name });
      }
    });
    p.po.observe({ entryTypes: ["longtask"] });
  } catch (e) { p.errors.push(String(e)); }
  const loop = (t) => {
    if (!window.__wtPerf || !window.__wtPerf.active) return;
    window.__wtPerf.frames.push(t);
    window.__wtPerf.raf = requestAnimationFrame(loop);
  };
  window.__wtPerf.raf = requestAnimationFrame(loop);
  return true;
})()
`;
const STOP_SAMPLER = `
(() => {
  const p = window.__wtPerf;
  if (!p) return null;
  p.active = false;
  cancelAnimationFrame(p.raf);
  try { p.po?.disconnect(); } catch {}
  return {
    start: p.start,
    end: performance.now(),
    frames: p.frames,
    longTasks: p.longTasks,
    errors: p.errors,
  };
})()
`;

async function startSampler(cdp) {
  await cdp.evaluate(START_SAMPLER);
}
async function stopSampler(cdp) {
  const raw = await cdp.evaluate(STOP_SAMPLER);
  return { raw, stats: frameStats(raw) };
}

function frameStats(raw) {
  if (!raw || !Array.isArray(raw.frames) || raw.frames.length < 2) {
    return { samples: raw?.frames?.length ?? 0, durationMs: raw ? round(raw.end - raw.start, 1) : 0 };
  }
  const f = raw.frames;
  const deltas = [];
  for (let i = 1; i < f.length; i++) deltas.push(f[i] - f[i - 1]);
  const sorted = [...deltas].sort((a, b) => a - b);
  const work = f[f.length - 1] - f[0];
  const avg = work / (f.length - 1);
  const p95 = sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.95))];
  const p99 = sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * 0.99))];
  const max = sorted[sorted.length - 1];
  const interval = 1000 / FIXED_FPS;
  const jank = deltas.filter((d) => d > interval * 1.5).length;
  const severe = deltas.filter((d) => d > interval * 2).length;
  const verySevere = deltas.filter((d) => d > interval * 3).length;
  const longTasks = raw.longTasks || [];
  const lt50 = longTasks.filter((t) => t.duration > 50);
  return {
    samples: f.length,
    durationMs: round(raw.end - raw.start, 1),
    workMs: round(work, 1),
    fps: round(((f.length - 1) / work) * 1000, 2),
    avgFrameMs: round(avg, 2),
    p95FrameMs: round(p95, 2),
    p99FrameMs: round(p99, 2),
    maxFrameMs: round(max, 2),
    jankFrames: jank,
    severeFrames: severe,
    verySevereFrames: verySevere,
    droppedFrameRatioPct: round((verySevere / deltas.length) * 100, 2),
    longTasks50ms: lt50.length,
    longestLongTaskMs: longTasks.length ? round(Math.max(...longTasks.map((t) => t.duration)), 2) : 0,
    longTaskDetails: longTasks.slice(0, 12).map((t) => ({ dur: round(t.duration, 1), name: t.name })),
    longTaskObserverErrors: raw.errors || [],
  };
}

async function startTrace(cdp) {
  const events = [];
  const off = cdp.on("Tracing.dataCollected", (params) => {
    if (Array.isArray(params.value)) events.push(...params.value);
  });
  let doneResolve;
  const done = new Promise((r) => (doneResolve = r));
  const offDone = cdp.on("Tracing.tracingComplete", () => doneResolve());
  await cdp.send("Tracing.start", {
    categories:
      "devtools.timeline,blink.user_timing,disabled-by-default-devtools.timeline,loading",
    transferMode: "ReportEvents",
  });
  return {
    events,
    async stop() {
      await cdp.send("Tracing.end");
      await Promise.race([done, sleep(12000)]);
      off();
      offDone();
      return events;
    },
  };
}

function traceMainThreadStats(events) {
  // Map CrRendererMain threads, then summarize RunTask / event durations.
  const mainThreads = new Set();
  for (const e of events) {
    if (e.ph === "M" && e.name === "thread_name" && e.args?.name === "CrRendererMain") {
      mainThreads.add(`${e.pid}:${e.tid}`);
    }
  }
  const runs = [];
  const names = {
    RunTask: 0,
    FunctionCall: 0,
    EventDispatch: 0,
    UpdateLayoutTree: 0,
    Layout: 0,
    Paint: 0,
    CompositeLayers: 0,
  };
  for (const e of events) {
    if (e.ph !== "X" || typeof e.dur !== "number") continue;
    if (!mainThreads.has(`${e.pid}:${e.tid}`)) continue;
    if (e.name === "RunTask") runs.push(e.dur / 1000);
    if (Object.hasOwn(names, e.name)) names[e.name] += 1;
  }
  runs.sort((a, b) => b - a);
  const over50 = runs.filter((d) => d > 50);
  return {
    mainThreads: mainThreads.size,
    runTaskCount: runs.length,
    runTaskOver50ms: over50.length,
    runTaskOver16ms: runs.filter((d) => d > 16).length,
    longestRunTaskMs: runs.length ? round(runs[0], 2) : 0,
    topRunTasksMs: runs.slice(0, 10).map((d) => round(d, 2)),
    eventCounts: names,
    note: "RunTask durations from CrRendererMain threads in the captured Trace window.",
  };
}

async function perfMetrics(cdp) {
  const res = await cdp.send("Performance.getMetrics");
  const map = {};
  for (const m of res.metrics || []) map[m.name] = m.value;
  return map;
}

function processTreeSnapshot() {
  const ps = `
$ErrorActionPreference='SilentlyContinue'
$root = Get-Process toolbox-app | Sort-Object StartTime -Descending | Select-Object -First 1
if (-not $root) { '{"found":false}'; exit 0 }
$all = Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name
$ids = New-Object 'System.Collections.Generic.HashSet[int]'
[void]$ids.Add([int]$root.Id)
$changed = $true
while ($changed) {
  $changed = $false
  foreach ($p in $all) {
    if ($ids.Contains([int]$p.ParentProcessId) -and -not $ids.Contains([int]$p.ProcessId)) {
      [void]$ids.Add([int]$p.ProcessId); $changed = $true
    }
  }
}
$rows = @()
foreach ($procId in $ids) {
  $gp = Get-Process -Id $procId -ErrorAction SilentlyContinue
  if ($gp) {
    $rows += [pscustomobject]@{ id=$gp.Id; name=$gp.ProcessName; cpu=[double]$gp.CPU; ws=[int64]$gp.WorkingSet64; private=[int64]$gp.PrivateMemorySize64 }
  }
}
$total = [pscustomobject]@{
  found=$true; ts=[DateTimeOffset]::Now.ToUnixTimeMilliseconds();
  cpuSec=($rows | Measure-Object -Property cpu -Sum).Sum;
  wsBytes=($rows | Measure-Object -Property ws -Sum).Sum;
  privateBytes=($rows | Measure-Object -Property private -Sum).Sum;
  processes=@($rows | ForEach-Object { [pscustomobject]@{ id=$_.id; name=$_.name; cpuSec=$_.cpu; wsMB=[math]::Round($_.ws/1MB,1) } })
}
$total | ConvertTo-Json -Depth 4 -Compress
`;
  try {
    const out = execFileSync("powershell", ["-NoProfile", "-Command", ps], {
      encoding: "utf8",
      timeout: 15000,
    }).trim();
    const parsed = JSON.parse(out);
    if (parsed.found) {
      parsed.wsMB = round(parsed.wsBytes / (1024 * 1024), 1);
      parsed.privateMB = round(parsed.privateBytes / (1024 * 1024), 1);
      parsed.cpuSec = round(parsed.cpuSec, 3);
    }
    return parsed;
  } catch (e) {
    return { found: false, error: String(e).slice(0, 300) };
  }
}

/* ───────────────────────── scenarios ───────────────────────── */

async function scenarioA(cdp) {
  const result = { id: "A", name: "10 hot switches: classic <-> leafy-mist, light <-> dark" };
  await clickNav(cdp, "settings");
  await waitFor(
    cdp,
    `document.querySelector('[data-testid="skin-classic"], [data-testid="skin-leafy-mist"]') || window.__wtFindByText('.content','button',['晨露工坊'])`,
    7000
  );
  await sleep(450);
  const startState = await state(cdp);
  result.startState = startState;
  const memBefore = await perfMetrics(cdp);

  let trace = null;
  if (TRACE) trace = await startTrace(cdp);
  await startSampler(cdp);

  const plan = [];
  for (let i = 0; i < 10; i++) {
    plan.push({
      skin: i % 2 === 0 ? "leafy-mist" : "classic",
      theme: Math.floor(i / 2) % 2 === 0 ? "light" : "dark",
    });
  }
  const steps = [];
  for (let i = 0; i < plan.length; i++) {
    const { skin, theme } = plan[i];
    const t0 = Date.now();
    const data = await cdp.evaluate(`(async () => {
        const start = performance.now();
        const content = document.querySelector('.content') || document;
        const norm = (e) => (e.textContent || '').replace(/\\s+/g, ' ').trim();
        const findBtn = (testId, hints, sel) => {
          let el = testId ? document.querySelector('[data-testid="' + testId + '"]') : null;
          if (!el) {
            const nodes = [...content.querySelectorAll(sel)].filter(e => e.offsetParent !== null);
            for (const h of hints) { el = nodes.find(e => norm(e) === h) || nodes.find(e => norm(e).includes(h)); if (el) break; }
          }
          return el;
        };
        const skinEl = findBtn(${JSON.stringify(skin === "leafy-mist" ? "skin-leafy-mist" : "skin-classic")}, ${JSON.stringify(skin === "leafy-mist" ? ["晨露工坊"] : ["经典"])}, 'button');
        if (skinEl) skinEl.click();
        // Let skin state commit first, then toggle theme, so both axes are exercised independently.
        await new Promise(r => setTimeout(r, 50));
        const themeEl = findBtn(${JSON.stringify(`theme-${theme}`)}, ${JSON.stringify(theme === "light" ? ["浅色"] : ["深色"])}, '[role=tab],button');
        if (themeEl) themeEl.click();
        const targetSkin = ${JSON.stringify(skin)};
        const targetTheme = ${JSON.stringify(theme)};
        let ok = false;
        const deadline = start + 2500;
        while (performance.now() < deadline) {
          const d = document.documentElement.dataset;
          if (d.skin === targetSkin && d.theme === targetTheme) { ok = true; break; }
          await new Promise(r => requestAnimationFrame(r));
        }
        await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
        const r = document.documentElement;
        return { elapsedMs: performance.now() - start, ok, skin: r.dataset.skin, theme: r.dataset.theme, bg: r.dataset.bg, skinFound: !!skinEl, themeFound: !!themeEl };
      })()`);
    await sleep(260);
    steps.push({ i: i + 1, want: { skin, theme }, wallMs: Date.now() - t0, ...data });
  }
  const { stats, raw } = await stopSampler(cdp);
  const traceEvents = trace ? await trace.stop() : null;
  if (traceEvents) {
    fs.writeFileSync(path.join(OUT_DIR, "scenario-A.trace.json"), JSON.stringify({ traceEvents }));
    result.trace = traceMainThreadStats(traceEvents);
  }
  const memAfter = await perfMetrics(cdp);
  const finalState = await state(cdp);
  result.steps = steps;
  result.stepsOk = steps.filter((s) => s.ok).length;
  result.switchLatencyMs = {
    min: round(Math.min(...steps.map((s) => s.elapsedMs))),
    avg: round(steps.reduce((a, s) => a + s.elapsedMs, 0) / steps.length),
    max: round(Math.max(...steps.map((s) => s.elapsedMs))),
  };
  result.frames = stats;
  result.rawFrameWindowMs = round(raw.end - raw.start, 1);
  result.memory = {
    jsHeapBeforeMB: round((memBefore.JSHeapUsedSize || 0) / 1048576, 2),
    jsHeapAfterMB: round((memAfter.JSHeapUsedSize || 0) / 1048576, 2),
    nodesAfter: memAfter.Nodes ?? null,
    documentsAfter: memAfter.Documents ?? null,
  };
  result.finalState = finalState;
  await safeClick(cdp, { testId: "skin-leafy-mist", scope: ".content", selector: "button", hints: ["晨露工坊"] });
  await safeClick(cdp, { testId: "theme-dark", scope: ".content", selector: "[role=tab],button", hints: ["深色"] });
  await sleep(500);
  await screenshot(cdp, "A-leafy-dark-settings.png");
  await safeClick(cdp, { testId: "theme-light", scope: ".content", selector: "[role=tab],button", hints: ["浅色"] });
  await sleep(500);
  await screenshot(cdp, "A-leafy-light-settings.png");
  await safeClick(cdp, { testId: "theme-dark", scope: ".content", selector: "[role=tab],button", hints: ["深色"] });
  await sleep(350);
  return result;
}

async function screenshot(cdp, name) {
  try {
    const shot = await cdp.send("Page.captureScreenshot", { format: "png" });
    fs.writeFileSync(path.join(OUT_DIR, name), Buffer.from(shot.data, "base64"));
  } catch (e) {
    console.warn("[warn] screenshot failed", name, e.message);
  }
}

async function scenarioB(cdp) {
  const result = { id: "B", name: "Rapid page round trips across all five pages" };
  await clickNav(cdp, "home");
  await sleep(500);
  await startSampler(cdp);
  const seq = [
    "plugins", "schedules", "logs", "settings", "home",
    "plugins", "schedules", "logs", "settings", "home",
    "plugins", "schedules", "logs", "settings", "home",
  ];
  const snapshots = [];
  for (const id of seq) {
    await clickNav(cdp, id);
    await sleep(210);
    snapshots.push(await state(cdp));
  }
  const { stats, raw } = await stopSampler(cdp);
  result.navSequence = seq;
  result.frames = stats;
  result.rawFrameWindowMs = round(raw.end - raw.start, 1);
  result.finalState = snapshots[snapshots.length - 1];
  result.pagesVisited = [...new Set(snapshots.map((s) => s.nav))];
  result.navOk = snapshots.filter((s, i) => s.nav === seq[i]).length;
  await sleep(300);
  return result;
}

async function ensureLeafyWallpaper(cdp, { theme = "dark", blur = 14 } = {}) {
  await clickNav(cdp, "settings");
  await sleep(500);
  await safeClick(cdp, { testId: "skin-leafy-mist", scope: ".content", selector: "button", hints: ["晨露工坊"] });
  await sleep(120);
  await safeClick(cdp, { testId: `theme-${theme}`, scope: ".content", selector: "[role=tab],button", hints: [theme === "dark" ? "深色" : "浅色"] });
  await sleep(350);
  try {
    await setRangeByLabel(cdp, "模糊", blur);
    await sleep(350);
  } catch (e) {
    console.warn("[warn] could not set blur slider", e.message);
  }
}

async function scenarioC(cdp) {
  const result = { id: "C", name: "Wallpaper + blur: plugin tabs, health collapse, long log scroll" };
  await ensureLeafyWallpaper(cdp, { theme: "dark", blur: 14 });
  const preState = await state(cdp);
  result.preState = preState;
  const bgLayer = await cdp.evaluate(`(() => {
    const bg = document.querySelector('.bg-layer');
    const cs = bg ? getComputedStyle(bg) : null;
    return {
      bgImage: cs ? cs.backgroundImage.slice(0, 120) : null,
      bgOpacity: cs?.opacity ?? null,
      bgFilter: cs?.filter ?? null,
      scrim: getComputedStyle(document.documentElement).getPropertyValue('--bg-scrim').trim(),
      sidebarBackdrop: getComputedStyle(document.querySelector('.sidebar') || document.body).backdropFilter,
      glassBackdrop: (() => { const el = document.querySelector('.lm-glass'); return el ? getComputedStyle(el).backdropFilter : null; })(),
    };
  })()`);
  result.background = bgLayer;
  // capture initial glass card once rendered
  const memBefore = await perfMetrics(cdp);
  await startSampler(cdp);

  // 1) Home health collapse/expand x3
  await clickNav(cdp, "home");
  await waitFor(cdp, `document.querySelector('[data-testid="health-toggle"]') || document.querySelector('.lm-home-health')`, 5000);
  await sleep(500);
  const healthToggleSpecs = [
    { testId: "health-toggle" },
    { scope: ".lm-home-health", selector: "button[aria-expanded],button", hints: ["环境健康度", "收起", "展开"] },
  ];
  for (let i = 0; i < 3; i++) {
    let ok = false;
    for (const spec of healthToggleSpecs) {
      const r = await safeClick(cdp, spec);
      if (r) { ok = true; break; }
    }
    if (!ok) {
      // last-resort: click the first aria-expanded button in the health card
      await cdp.evaluate(`(() => { const b = document.querySelector('.content button[aria-expanded]'); if (b) b.click(); return !!b; })()`);
    }
    await sleep(390);
    for (const spec of healthToggleSpecs) {
      const r = await safeClick(cdp, spec);
      if (r) { ok = true; break; }
    }
    if (!ok) {
      await cdp.evaluate(`(() => { const b = document.querySelector('.content button[aria-expanded]'); if (b) b.click(); return !!b; })()`);
    }
    await sleep(390);
  }
  result.healthToggles = 6;

  // 2) Plugin tabs x2 cycles under wallpaper blur
  await clickNav(cdp, "plugins");
  await waitFor(cdp, `document.querySelector('.pp-layout, .lm-pl-layout, .lm-pl-detail, [data-plugin-id]')`, 6000);
  await sleep(700);
  const selected = await cdp.evaluate(`(() => {
    const first = document.querySelector('.content [data-plugin-id]') || document.querySelector('.pp-item, .lm-pl-item');
    if (first) first.click();
    return !!first;
  })()`);
  result.pluginSelected = selected;
  await sleep(600);
  const tabCycles = [];
  for (let cycle = 0; cycle < 2; cycle++) {
    for (const tab of ["overview", "config", "logs", "config", "overview"]) {
      const r = await safeClick(cdp, {
        testId: `plugin-tab-${tab}`,
        scope: ".content",
        selector: "[role=tab],button",
        hints: [tab === "overview" ? "概览" : tab === "config" ? "配置" : "日志"],
      });
      await sleep(260);
      tabCycles.push({ tab, ok: !!r });
    }
  }
  result.pluginTabClicks = tabCycles.length;
  result.pluginTabClicksOk = tabCycles.filter((x) => x.ok).length;

  // 3) Long log scroll (history mode if available, otherwise live)
  await clickNav(cdp, "logs");
  await waitFor(cdp, `document.querySelector('.lm-log-list, .lp-list')`, 6000);
  await sleep(650);
  const historyClicked = await safeClick(cdp, {
    testId: "logs-mode-history",
    scope: ".content",
    selector: "[role=tab],button",
    hints: ["历史文件"],
  });
  await sleep(700);
  result.logHistoryModeClicked = !!historyClicked;
  const scrollInfo = await cdp.evaluate(`(async () => {
    // The leafy log list is a card with an inner scroll region; prefer whichever
    // candidate actually overflows vertically (history mode must produce rows to scroll).
    const candidates = [...document.querySelectorAll('.lm-log-scroll, .lm-log-list, .lp-list')];
    const el = candidates.find((c) => c.scrollHeight > c.clientHeight + 4) || candidates[0];
    if (!el) return { ok: false };
    const scrollerClass = String(el.className);
    const max = Math.max(0, el.scrollHeight - el.clientHeight);
    const steps = 24;
    for (let round = 0; round < 2; round++) {
      for (let i = 0; i <= steps; i++) {
        el.scrollTop = (max * i) / steps;
        await new Promise(r => requestAnimationFrame(r));
      }
      el.scrollTop = 0;
      await new Promise(r => requestAnimationFrame(r));
    }
    return { ok: true, scrollerClass, rows: document.querySelectorAll('.lm-log-item, .lm-log-row, .lp-row').length, scrollHeight: el.scrollHeight, clientHeight: el.clientHeight, maxScroll: max, candidates: candidates.map(c => ({ cls: String(c.className), sh: c.scrollHeight, ch: c.clientHeight })) };
  })()`);
  result.logScroll = scrollInfo;
  await sleep(300);
  const { stats, raw } = await stopSampler(cdp);
  const memAfter = await perfMetrics(cdp);
  result.frames = stats;
  result.rawFrameWindowMs = round(raw.end - raw.start, 1);
  result.memory = {
    jsHeapBeforeMB: round((memBefore.JSHeapUsedSize || 0) / 1048576, 2),
    jsHeapAfterMB: round((memAfter.JSHeapUsedSize || 0) / 1048576, 2),
    nodesAfter: memAfter.Nodes ?? null,
    documentsAfter: memAfter.Documents ?? null,
  };
  result.finalState = await state(cdp);
  await screenshot(cdp, "C-logs-wallpaper.png");
  return result;
}

async function scenarioD(cdp) {
  const result = { id: "D", name: "10 s idle on leafy-mist home (micro-animations)" };
  await ensureLeafyWallpaper(cdp, { theme: "dark", blur: 0 });
  await clickNav(cdp, "home");
  await waitFor(cdp, `document.querySelector('.lm-home-hero, .lm-home') || document.querySelector('.hp')`, 5000);
  // Let the idle gate settle: continuous ambient animations pause after 3 s without input.
  await sleep(3600);
  const beforeProc = processTreeSnapshot();
  const beforePerf = await perfMetrics(cdp);
  const t0 = Date.now();
  await sleep(10000);
  const elapsed = (Date.now() - t0) / 1000;
  const afterPerf = await perfMetrics(cdp);
  const afterProc = processTreeSnapshot();
  const animations = await cdp.evaluate(`(() => {
    try {
      return document.getAnimations().map(a => ({
        name: a.animationName || a.id || a.constructor.name,
        state: a.playState,
        target: (a.effect && a.effect.target && a.effect.target.className) ? String(a.effect.target.className).slice(0, 80) : '',
        iterations: a.effect && a.effect.getTiming ? a.effect.getTiming().iterations : null,
      })).slice(0, 40);
    } catch (e) { return [{ error: String(e) }]; }
  })()`);
  const deltaMetric = (name) => round((afterPerf[name] || 0) - (beforePerf[name] || 0), 4);
  const cpuDelta =
    beforeProc.found && afterProc.found ? afterProc.cpuSec - beforeProc.cpuSec : null;
  result.durationSec = round(elapsed, 2);
  result.idle = {
    processCpuDeltaSec: cpuDelta === null ? null : round(cpuDelta, 3),
    processCpuSingleCorePct: cpuDelta === null ? null : round((cpuDelta / elapsed) * 100, 2),
    taskDurationDeltaMs: round(deltaMetric("TaskDuration") * 1000, 1),
    scriptDurationDeltaMs: round(deltaMetric("ScriptDuration") * 1000, 1),
    layoutDurationDeltaMs: round(deltaMetric("LayoutDuration") * 1000, 1),
    recalcStyleDeltaMs: round(deltaMetric("RecalcStyleDuration") * 1000, 1),
    jsHeapBeforeMB: round((beforePerf.JSHeapUsedSize || 0) / 1048576, 2),
    jsHeapAfterMB: round((afterPerf.JSHeapUsedSize || 0) / 1048576, 2),
    processWsBeforeMB: beforeProc.wsMB ?? null,
    processWsAfterMB: afterProc.wsMB ?? null,
    processPrivateAfterMB: afterProc.privateMB ?? null,
    animationsRunning: animations.filter((a) => a.state === "running").length,
    animationNames: [...new Set(animations.map((a) => a.name).filter(Boolean))],
    processesAfter: afterProc.processes || [],
  };
  result.finalState = await state(cdp);
  return result;
}

/* ───────────────────────── main ───────────────────────── */

async function main() {
  const { cdp, target } = await connect();
  await installHelpers(cdp);
  const appInfo = await cdp.evaluate(`(() => ({
    ua: navigator.userAgent,
    webview: (navigator.userAgent.match(/Edg\\/([0-9.]+)/) || [])[1] || null,
    platform: navigator.platform,
    tauri: typeof window.__TAURI_INTERNALS__ !== 'undefined',
  }))()`).catch(() => ({}));
  const results = {
    harness: "toolbox/scripts/theme-perf.mjs",
    generatedAt: nowIso(),
    target: { title: target.title, url: target.url },
    appInfo,
    initialState: await state(cdp),
    scenarios: {},
  };
  for (const id of SCENARIOS) {
    console.log(`[scenario ${id}] start`);
    let r;
    if (id === "A") r = await scenarioA(cdp);
    else if (id === "B") r = await scenarioB(cdp);
    else if (id === "C") r = await scenarioC(cdp);
    else if (id === "D") r = await scenarioD(cdp);
    else {
      console.warn(`unknown scenario ${id}; skipped`);
      continue;
    }
    results.scenarios[id] = r;
    console.log(
      `[scenario ${id}] done`,
      r.frames
        ? `fps=${r.frames.fps} avg=${r.frames.avgFrameMs}ms p95=${r.frames.p95FrameMs}ms max=${r.frames.maxFrameMs}ms long>50=${r.frames.longTasks50ms}`
        : r.idle
          ? `cpu=${r.idle.processCpuSingleCorePct}% task=${r.idle.taskDurationDeltaMs}ms`
          : ""
    );
  }
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  const jsonPath = path.join(OUT_DIR, `theme-perf-${stamp}.json`);
  fs.writeFileSync(jsonPath, JSON.stringify(results, null, 2));
  fs.writeFileSync(path.join(OUT_DIR, "theme-perf-latest.json"), JSON.stringify(results, null, 2));
  console.log("wrote", jsonPath);
  cdp.close();
}

main().catch((err) => {
  console.error("theme-perf failed:", err);
  // The debugger WebSocket keeps the event loop alive; exit explicitly after failure.
  process.exit(1);
});
