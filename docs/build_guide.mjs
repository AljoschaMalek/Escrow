#!/usr/bin/env node
/**
 * Generates `docs/Escrow_User_Guide.pdf` directly from live `escrow` compiler outputs.
 *
 * Usage:
 *   cargo build
 *   node docs/build_guide.mjs
 *
 * Produces:
 *   docs/guide.html             (reproducible HTML + inline SVG source)
 *   docs/Escrow_User_Guide.pdf  (print-ready A4 PDF via headless Edge/Chrome)
 */

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')), '..');
const ESCROW_BIN = path.join(ROOT, 'target', 'debug', process.platform === 'win32' ? 'escrow.exe' : 'escrow');
const HTML_OUT = path.join(ROOT, 'docs', 'guide.html');
const PDF_OUT = path.join(ROOT, 'docs', 'Escrow_User_Guide.pdf');

function ensureBuilt() {
  if (!fs.existsSync(ESCROW_BIN)) {
    console.log('Building escrow binary...');
    const res = spawnSync('cargo', ['build'], { cwd: ROOT, stdio: 'inherit' });
    if (res.status !== 0) process.exit(res.status ?? 1);
  }
}

function runEscrow(args) {
  const res = spawnSync(ESCROW_BIN, args, { cwd: ROOT, encoding: 'utf8' });
  return {
    status: res.status ?? 0,
    stdout: (res.stdout || '').replace(/\r\n/g, '\n').trim(),
    stderr: (res.stderr || '').replace(/\r\n/g, '\n').trim(),
  };
}

function escHtml(str) {
  return str
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function findBrowser() {
  const candidates = [
    'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
    'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
    'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/microsoft-edge',
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  throw new Error('No headless Edge/Chrome executable found to render PDF.');
}

ensureBuilt();

// Capture 100% live compiler artifacts straight from `escrow`!
const demoJson = JSON.parse(runEscrow(['examples/demo.esc', '--dump-json']).stdout);
const demoSource = fs.readFileSync(path.join(ROOT, 'examples', 'demo.esc'), 'utf8').replace(/\r\n/g, '\n').trim();
const demoAuditFull = runEscrow(['examples/demo.esc', '--trace-audit']).stdout;
const demoHeapFull = runEscrow(['examples/demo.esc', '--trace-heap']).stdout;

const dropFlagCfg = runEscrow(['tests/fixtures/slice2_drop_flag_conditional.esc', '--dump-cfg', '--check']).stdout;
const dropFlagSrc = fs.readFileSync(path.join(ROOT, 'tests/fixtures/slice2_drop_flag_conditional.esc'), 'utf8').replace(/\r\n/g, '\n').trim();
const maybeConsumeSrc = (() => {
  const start = dropFlagSrc.indexOf('fn maybe_consume');
  const end = dropFlagSrc.indexOf('\nfn main');
  if (start >= 0 && end > start) return dropFlagSrc.slice(start, end).trim();
  return dropFlagSrc;
})();

const conflictRes = runEscrow(['tests/fixtures/slice3_borrow_conflict.esc', '--trace-audit']);
const uamRes = runEscrow(['tests/fixtures/slice2_use_after_move.esc']);
const danglingRes = runEscrow(['tests/fixtures/slice3_dangling_block.esc']);

// Extract just `fn main` from demo's audit trace for a super-focused walkthrough table
const mainAuditTrace = (() => {
  const marker = '--- fn main';
  const idx = demoAuditFull.indexOf(marker);
  if (idx === -1) return demoAuditFull;
  const sub = demoAuditFull.slice(idx);
  // Strip runtime stdout lines after `[T ] | return`
  const lines = sub.split('\n');
  const endIdx = lines.findIndex((l) => l.includes('[T ] | return'));
  return (endIdx >= 0 ? lines.slice(0, endIdx + 1) : lines).join('\n');
})();

// Extract just `fn maybe_consume` from dropFlagCfg
const maybeConsumeCfg = (() => {
  const start = dropFlagCfg.indexOf('fn maybe_consume');
  const end = dropFlagCfg.indexOf('\nfn main');
  if (start >= 0 && end > start) return dropFlagCfg.slice(start, end).trim();
  return dropFlagCfg;
})();

// Extract Stage 5 heap trace table cleanly
const demoHeapTrace = (() => {
  const idx = demoHeapFull.indexOf('=== Stage 5:');
  return idx >= 0 ? demoHeapFull.slice(idx).trim() : demoHeapFull;
})();

// Build interactive-quality SVG diagrams (100% vector for razor-sharp PDF print)

const svgPipeline = `
<svg viewBox="0 0 760 218" width="100%" xmlns="http://www.w3.org/2000/svg" style="display:block;">
  <defs>
    <marker id="arr" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 0 1 L 10 5 L 0 9 z" fill="#64748b"/>
    </marker>
    <filter id="sh" x="-4%" y="-4%" width="108%" height="114%">
      <feDropShadow dx="0" dy="1.5" stdDeviation="1.8" flood-color="#0f172a" flood-opacity="0.07"/>
    </filter>
  </defs>

  <!-- Stage boxes -->
  <!-- Stage 1 -->
  <g filter="url(#sh)">
    <rect x="6" y="14" width="134" height="132" rx="8" fill="#ffffff" stroke="#cbd5e1" stroke-width="1.2"/>
    <rect x="6" y="14" width="134" height="24" rx="8" fill="#1e293b"/>
    <rect x="6" y="28" width="134" height="10" fill="#1e293b"/>
    <text x="73" y="30" text-anchor="middle" fill="#ffffff" font-size="10.5" font-weight="700" font-family="Segoe UI, sans-serif">1. FRONTEND</text>
    <text x="16" y="55" fill="#0f172a" font-size="9.5" font-weight="600" font-family="Segoe UI, sans-serif">src/frontend/</text>
    <text x="16" y="71" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Lexer + Byte Spans</text>
    <text x="16" y="85" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Recursive Descent</text>
    <text x="16" y="99" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Import DAG Check</text>
    <rect x="14" y="114" width="118" height="22" rx="4" fill="#f1f5f9" stroke="#e2e8f0"/>
    <text x="73" y="128" text-anchor="middle" fill="#334155" font-size="8.3" font-family="Consolas, monospace">AstProgram (NodeId)</text>
  </g>

  <line x1="140" y1="80" x2="158" y2="80" stroke="#64748b" stroke-width="1.6" marker-end="url(#arr)"/>

  <!-- Stage 2 -->
  <g filter="url(#sh)">
    <rect x="160" y="14" width="134" height="132" rx="8" fill="#ffffff" stroke="#cbd5e1" stroke-width="1.2"/>
    <rect x="160" y="14" width="134" height="24" rx="8" fill="#0f766e"/>
    <rect x="160" y="28" width="134" height="10" fill="#0f766e"/>
    <text x="227" y="30" text-anchor="middle" fill="#ffffff" font-size="10.5" font-weight="700" font-family="Segoe UI, sans-serif">2. SEMA</text>
    <text x="170" y="55" fill="#0f172a" font-size="9.5" font-weight="600" font-family="Segoe UI, sans-serif">src/sema/</text>
    <text x="170" y="71" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Desugar for, +=, .m()</text>
    <text x="170" y="85" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Scopes → VarId</text>
    <text x="170" y="99" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• isCopyable &amp; Drop</text>
    <rect x="168" y="114" width="118" height="22" rx="4" fill="#f0fdfa" stroke="#99f6e4"/>
    <text x="227" y="128" text-anchor="middle" fill="#115e59" font-size="8.3" font-family="Consolas, monospace">CoreTree + TypeMap</text>
  </g>

  <line x1="294" y1="80" x2="312" y2="80" stroke="#64748b" stroke-width="1.6" marker-end="url(#arr)"/>

  <!-- Stage 3 -->
  <g filter="url(#sh)">
    <rect x="314" y="14" width="134" height="132" rx="8" fill="#ffffff" stroke="#cbd5e1" stroke-width="1.2"/>
    <rect x="314" y="14" width="134" height="24" rx="8" fill="#4338ca"/>
    <rect x="314" y="28" width="134" height="10" fill="#4338ca"/>
    <text x="381" y="30" text-anchor="middle" fill="#ffffff" font-size="10.5" font-weight="700" font-family="Segoe UI, sans-serif">3. CFG BUILDER</text>
    <text x="324" y="55" fill="#0f172a" font-size="9.5" font-weight="600" font-family="Segoe UI, sans-serif">src/cfg/</text>
    <text x="324" y="71" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Flatten Expr → Temps</text>
    <text x="324" y="85" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• BasicBlocks + Edges</text>
    <text x="324" y="99" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• LIFO Free/Dead</text>
    <rect x="322" y="114" width="118" height="22" rx="4" fill="#eef2ff" stroke="#c7d2fe"/>
    <text x="381" y="128" text-anchor="middle" fill="#3730a3" font-size="8.3" font-family="Consolas, monospace">CfgProgram (MIR)</text>
  </g>

  <line x1="448" y1="80" x2="466" y2="80" stroke="#64748b" stroke-width="1.6" marker-end="url(#arr)"/>

  <!-- Stage 4 (Highlighted Crown Jewel) -->
  <g filter="url(#sh)">
    <rect x="468" y="10" width="138" height="140" rx="8" fill="#fff7ed" stroke="#ea580c" stroke-width="1.8"/>
    <rect x="468" y="10" width="138" height="25" rx="8" fill="#c2410c"/>
    <rect x="468" y="25" width="138" height="10" fill="#c2410c"/>
    <text x="537" y="27" text-anchor="middle" fill="#ffffff" font-size="10.5" font-weight="700" font-family="Segoe UI, sans-serif">4. BORROW CHECK</text>
    <text x="478" y="52" fill="#9a3412" font-size="9.5" font-weight="700" font-family="Segoe UI, sans-serif">src/borrowck/</text>
    <text x="478" y="68" fill="#431407" font-size="8.5" font-family="Segoe UI, sans-serif">P1: Forward Moves</text>
    <text x="478" y="81" fill="#431407" font-size="8.5" font-family="Segoe UI, sans-serif">P1.5: Drop Elaboration</text>
    <text x="478" y="94" fill="#431407" font-size="8.5" font-family="Segoe UI, sans-serif">P2: Backward Liveness</text>
    <text x="478" y="107" fill="#431407" font-size="8.5" font-family="Segoe UI, sans-serif">P3: NLL Access Audit</text>
    <rect x="476" y="118" width="122" height="22" rx="4" fill="#ffedd5" stroke="#fdba74"/>
    <text x="537" y="132" text-anchor="middle" fill="#9a3412" font-size="8.2" font-weight="600" font-family="Consolas, monospace">Verified CFG + Trace</text>
  </g>

  <line x1="606" y1="80" x2="624" y2="80" stroke="#64748b" stroke-width="1.6" marker-end="url(#arr)"/>

  <!-- Stage 5 -->
  <g filter="url(#sh)">
    <rect x="626" y="14" width="128" height="132" rx="8" fill="#ffffff" stroke="#cbd5e1" stroke-width="1.2"/>
    <rect x="626" y="14" width="128" height="24" rx="8" fill="#15803d"/>
    <rect x="626" y="28" width="128" height="10" fill="#15803d"/>
    <text x="690" y="30" text-anchor="middle" fill="#ffffff" font-size="10.5" font-weight="700" font-family="Segoe UI, sans-serif">5. HEAP VM</text>
    <text x="636" y="55" fill="#0f172a" font-size="9.5" font-weight="600" font-family="Segoe UI, sans-serif">src/interp/</text>
    <text x="636" y="71" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Execute BasicBlocks</text>
    <text x="636" y="85" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• Runtime Drop Flags</text>
    <text x="636" y="99" fill="#475569" font-size="8.6" font-family="Segoe UI, sans-serif">• isFreed / Leak ICE</text>
    <rect x="634" y="114" width="112" height="22" rx="4" fill="#f0fdf4" stroke="#bbf7d0"/>
    <text x="690" y="128" text-anchor="middle" fill="#166534" font-size="8.3" font-family="Consolas, monospace">Output + HeapStats</text>
  </g>

  <!-- Inspection flag pills underneath each stage -->
  <g font-family="Consolas, monospace" font-size="8.5" text-anchor="middle">
    <line x1="73" y1="146" x2="73" y2="168" stroke="#94a3b8" stroke-dasharray="3,2"/>
    <rect x="26" y="168" width="94" height="22" rx="11" fill="#f1f5f9" stroke="#cbd5e1"/>
    <text x="73" y="182" fill="#1e293b">--dump-ast</text>

    <line x1="227" y1="146" x2="227" y2="168" stroke="#94a3b8" stroke-dasharray="3,2"/>
    <rect x="164" y="168" width="126" height="22" rx="11" fill="#f0fdfa" stroke="#5eead4"/>
    <text x="227" y="182" fill="#115e59">--dump-core / -types</text>

    <line x1="381" y1="146" x2="381" y2="168" stroke="#94a3b8" stroke-dasharray="3,2"/>
    <rect x="318" y="168" width="126" height="22" rx="11" fill="#eef2ff" stroke="#a5b4fc"/>
    <text x="381" y="182" fill="#3730a3">--dump-cfg / -dot</text>

    <line x1="537" y1="150" x2="537" y2="168" stroke="#ea580c" stroke-dasharray="3,2"/>
    <rect x="480" y="168" width="114" height="22" rx="11" fill="#ffedd5" stroke="#fb923c"/>
    <text x="537" y="182" fill="#9a3412" font-weight="700">--trace-audit</text>

    <line x1="690" y1="146" x2="690" y2="168" stroke="#16a34a" stroke-dasharray="3,2"/>
    <rect x="636" y="168" width="108" height="22" rx="11" fill="#f0fdf4" stroke="#86efac"/>
    <text x="690" y="182" fill="#166534">--trace-heap</text>
  </g>
  <text x="380" y="210" text-anchor="middle" fill="#64748b" font-size="8.6" font-family="Segoe UI, sans-serif">Use <tspan font-family="Consolas, monospace" fill="#0f172a">--dump-all</tspan> for every human-readable stage dump, or <tspan font-family="Consolas, monospace" fill="#0f172a">--dump-json</tspan> for a unified JSON bundle.</text>
</svg>
`;

const svgDropFlagCfg = `
<svg viewBox="0 0 430 290" width="100%" xmlns="http://www.w3.org/2000/svg" style="display:block;">
  <defs>
    <marker id="a2" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
      <path d="M 0 1 L 10 5 L 0 9 z" fill="#475569"/>
    </marker>
    <marker id="ag" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
      <path d="M 0 1 L 10 5 L 0 9 z" fill="#16a34a"/>
    </marker>
    <marker id="ar" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
      <path d="M 0 1 L 10 5 L 0 9 z" fill="#dc2626"/>
    </marker>
  </defs>

  <!-- bb0 -->
  <rect x="75" y="6" width="280" height="72" rx="7" fill="#ffffff" stroke="#4338ca" stroke-width="1.4"/>
  <rect x="75" y="6" width="280" height="20" rx="7" fill="#eef2ff"/>
  <rect x="75" y="18" width="280" height="8" fill="#eef2ff"/>
  <text x="85" y="20" fill="#3730a3" font-size="9.5" font-weight="700" font-family="Consolas, monospace">bb0 (entry)</text>
  <text x="345" y="20" text-anchor="end" fill="#0f766e" font-size="8.5" font-weight="600" font-family="Consolas, monospace">buf: Alive</text>
  <text x="85" y="39" fill="#0f172a" font-size="9" font-family="Consolas, monospace">[0] t0 = const 32</text>
  <text x="85" y="53" fill="#0f172a" font-size="9" font-family="Consolas, monospace">[1] buf = call create_buffer(copy t0)</text>
  <text x="85" y="69" fill="#4338ca" font-size="9" font-weight="600" font-family="Consolas, monospace">[T] branch flag → bb1, else bb2</text>

  <!-- Branch arrows -->
  <path d="M 155 78 L 108 112" stroke="#16a34a" stroke-width="1.6" fill="none" marker-end="url(#ag)"/>
  <text x="108" y="96" fill="#15803d" font-size="8.5" font-weight="700" font-family="Segoe UI, sans-serif">true</text>

  <path d="M 275 78 L 322 112" stroke="#dc2626" stroke-width="1.6" fill="none" marker-end="url(#ar)"/>
  <text x="307" y="96" fill="#b91c1c" font-size="8.5" font-weight="700" font-family="Segoe UI, sans-serif">false</text>

  <!-- bb1 (if_then) -->
  <rect x="10" y="114" width="206" height="58" rx="7" fill="#fff1f2" stroke="#e11d48" stroke-width="1.3"/>
  <rect x="10" y="114" width="206" height="19" rx="7" fill="#ffe4e6"/>
  <rect x="10" y="125" width="206" height="8" fill="#ffe4e6"/>
  <text x="19" y="127" fill="#9f1239" font-size="9.2" font-weight="700" font-family="Consolas, monospace">bb1 (if_then)</text>
  <text x="208" y="127" text-anchor="end" fill="#be123c" font-size="8.3" font-weight="700" font-family="Consolas, monospace">buf: Moved</text>
  <text x="19" y="146" fill="#0f172a" font-size="8.8" font-family="Consolas, monospace">[0] t1 = call consume(move buf)</text>
  <text x="19" y="162" fill="#475569" font-size="8.8" font-family="Consolas, monospace">[T] goto bb3</text>

  <!-- bb2 (if_else) -->
  <rect x="234" y="114" width="186" height="58" rx="7" fill="#f0fdf4" stroke="#16a34a" stroke-width="1.3"/>
  <rect x="234" y="114" width="186" height="19" rx="7" fill="#dcfce7"/>
  <rect x="234" y="125" width="186" height="8" fill="#dcfce7"/>
  <text x="243" y="127" fill="#166534" font-size="9.2" font-weight="700" font-family="Consolas, monospace">bb2 (if_else)</text>
  <text x="411" y="127" text-anchor="end" fill="#15803d" font-size="8.3" font-weight="700" font-family="Consolas, monospace">buf: Alive</text>
  <text x="243" y="146" fill="#64748b" font-size="8.8" font-style="italic" font-family="Segoe UI, sans-serif">(no instructions)</text>
  <text x="243" y="162" fill="#475569" font-size="8.8" font-family="Consolas, monospace">[T] goto bb3</text>

  <!-- Merge arrows -->
  <path d="M 113 172 L 165 206" stroke="#475569" stroke-width="1.5" fill="none" marker-end="url(#a2)"/>
  <path d="M 327 172 L 265 206" stroke="#475569" stroke-width="1.5" fill="none" marker-end="url(#a2)"/>

  <!-- Join badge -->
  <rect x="148" y="180" width="134" height="18" rx="9" fill="#ffedd5" stroke="#fb923c"/>
  <text x="215" y="192" text-anchor="middle" fill="#9a3412" font-size="8.3" font-weight="700" font-family="Consolas, monospace">join → buf: MaybeMoved</text>

  <!-- bb3 (if_merge) -->
  <rect x="52" y="208" width="326" height="76" rx="7" fill="#fff7ed" stroke="#ea580c" stroke-width="1.6"/>
  <rect x="52" y="208" width="326" height="20" rx="7" fill="#ffedd5"/>
  <rect x="52" y="220" width="326" height="8" fill="#ffedd5"/>
  <text x="62" y="222" fill="#9a3412" font-size="9.5" font-weight="700" font-family="Consolas, monospace">bb3 (if_merge)</text>
  <text x="368" y="222" text-anchor="end" fill="#c2410c" font-size="8.5" font-weight="700" font-family="Segoe UI, sans-serif">Drop Elaboration!</text>
  <text x="62" y="242" fill="#c2410c" font-size="9.2" font-weight="700" font-family="Consolas, monospace">[0] free? buf   // guarded by drop flag</text>
  <text x="62" y="257" fill="#475569" font-size="9" font-family="Consolas, monospace">[1] storage_dead buf;  [2] storage_dead flag</text>
  <text x="62" y="273" fill="#0f172a" font-size="9" font-weight="600" font-family="Consolas, monospace">[T] return</text>
</svg>
`;

const svgLattice = `
<svg viewBox="0 0 320 198" width="100%" xmlns="http://www.w3.org/2000/svg" style="display:block;">
  <defs>
    <marker id="al" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
      <path d="M 0 1 L 10 5 L 0 9 z" fill="#64748b"/>
    </marker>
  </defs>
  <!-- Top: MaybeMoved -->
  <rect x="92" y="8" width="136" height="32" rx="6" fill="#fef2f2" stroke="#dc2626" stroke-width="1.6"/>
  <text x="160" y="22" text-anchor="middle" fill="#991b1b" font-size="10" font-weight="700" font-family="Consolas, monospace">MaybeMoved(span)</text>
  <text x="160" y="34" text-anchor="middle" fill="#b91c1c" font-size="7.8" font-family="Segoe UI, sans-serif">reject read · emit free?</text>

  <!-- Mid row: Moved, MaybeUninit -->
  <rect x="14" y="76" width="112" height="32" rx="6" fill="#fff1f2" stroke="#e11d48" stroke-width="1.4"/>
  <text x="70" y="90" text-anchor="middle" fill="#9f1239" font-size="9.8" font-weight="700" font-family="Consolas, monospace">Moved(span)</text>
  <text x="70" y="102" text-anchor="middle" fill="#be123c" font-size="7.8" font-family="Segoe UI, sans-serif">reject read · delete free</text>

  <rect x="192" y="76" width="114" height="32" rx="6" fill="#fffbeb" stroke="#d97706" stroke-width="1.4"/>
  <text x="249" y="90" text-anchor="middle" fill="#92400e" font-size="9.8" font-weight="700" font-family="Consolas, monospace">MaybeUninit</text>
  <text x="249" y="102" text-anchor="middle" fill="#b45309" font-size="7.8" font-family="Segoe UI, sans-serif">reject read · emit free?</text>

  <!-- Bottom row: Alive, Uninit -->
  <rect x="44" y="150" width="98" height="34" rx="6" fill="#f0fdf4" stroke="#16a34a" stroke-width="1.6"/>
  <text x="93" y="165" text-anchor="middle" fill="#166534" font-size="10.2" font-weight="700" font-family="Consolas, monospace">Alive</text>
  <text x="93" y="177" text-anchor="middle" fill="#15803d" font-size="7.8" font-family="Segoe UI, sans-serif">usable · emit free</text>

  <rect x="180" y="150" width="98" height="34" rx="6" fill="#f1f5f9" stroke="#64748b" stroke-width="1.4"/>
  <text x="229" y="165" text-anchor="middle" fill="#334155" font-size="10.2" font-weight="700" font-family="Consolas, monospace">Uninit</text>
  <text x="229" y="177" text-anchor="middle" fill="#475569" font-size="7.8" font-family="Segoe UI, sans-serif">reject · delete free</text>

  <!-- Join edges -->
  <path d="M 93 150 L 146 42" stroke="#64748b" stroke-width="1.3" fill="none" marker-end="url(#al)"/>
  <path d="M 70 76 L 128 42" stroke="#64748b" stroke-width="1.3" fill="none" marker-end="url(#al)"/>
  <path d="M 249 76 L 194 42" stroke="#64748b" stroke-width="1.3" fill="none" marker-end="url(#al)"/>
  <path d="M 118 150 L 222 109" stroke="#64748b" stroke-width="1.3" fill="none" marker-end="url(#al)"/>
  <path d="M 229 150 L 245 109" stroke="#64748b" stroke-width="1.3" fill="none" marker-end="url(#al)"/>
  <path d="M 188 150 L 92 109" stroke="#94a3b8" stroke-width="1.1" stroke-dasharray="3,2" fill="none" marker-end="url(#al)"/>
</svg>
`;

const svgNllCompare = `
<svg viewBox="0 0 760 192" width="100%" xmlns="http://www.w3.org/2000/svg" style="display:block;">
  <!-- Left panel: NLL ACCEPTED -->
  <rect x="4" y="4" width="368" height="184" rx="8" fill="#f0fdf4" stroke="#86efac" stroke-width="1.4"/>
  <rect x="4" y="4" width="368" height="24" rx="8" fill="#15803d"/>
  <rect x="4" y="18" width="368" height="10" fill="#15803d"/>
  <text x="16" y="20" fill="#ffffff" font-size="10" font-weight="700" font-family="Segoe UI, sans-serif">ACCEPTED — slice3_nll_accept.esc (Non-Lexical Lifetime)</text>

  <!-- Left lines & lifeline bars -->
  <g font-family="Consolas, monospace" font-size="9.5" fill="#0f172a">
    <text x="16" y="48">1  let buf = create_buffer(64);</text>
    <text x="16" y="72">2  let r = view(buf);</text>
    <text x="16" y="96">3  print(r);</text>
    <text x="16" y="124">4  let w = edit(buf);</text>
    <text x="16" y="148">5  write(w, "ok");</text>
    <text x="16" y="172" fill="#64748b">6  // free buf</text>
  </g>
  <!-- r borrow bar (lines 2..3) -->
  <rect x="234" y="61" width="18" height="39" rx="9" fill="#0ea5e9" opacity="0.22" stroke="#0284c7" stroke-width="1.4"/>
  <circle cx="243" cy="69" r="3.5" fill="#0284c7"/>
  <circle cx="243" cy="93" r="3.5" fill="#0284c7"/>
  <text x="260" y="72" fill="#0369a1" font-size="8.3" font-weight="700" font-family="Segoe UI, sans-serif">r: view(buf) starts</text>
  <text x="260" y="96" fill="#0369a1" font-size="8.3" font-weight="700" font-family="Segoe UI, sans-serif">last use → r ends!</text>

  <!-- w borrow bar (lines 4..5) -->
  <rect x="234" y="113" width="18" height="39" rx="9" fill="#f97316" opacity="0.22" stroke="#ea580c" stroke-width="1.4"/>
  <circle cx="243" cy="121" r="3.5" fill="#ea580c"/>
  <circle cx="243" cy="145" r="3.5" fill="#ea580c"/>
  <text x="260" y="124" fill="#c2410c" font-size="8.3" font-weight="700" font-family="Segoe UI, sans-serif">w: edit(buf) safe ✓</text>
  <text x="260" y="148" fill="#c2410c" font-size="8.3" font-weight="700" font-family="Segoe UI, sans-serif">last use → w ends!</text>

  <!-- Right panel: BORROW CONFLICT -->
  <rect x="388" y="4" width="368" height="184" rx="8" fill="#fef2f2" stroke="#fca5a5" stroke-width="1.4"/>
  <rect x="388" y="4" width="368" height="24" rx="8" fill="#b91c1c"/>
  <rect x="388" y="18" width="368" height="10" fill="#b91c1c"/>
  <text x="400" y="20" fill="#ffffff" font-size="10" font-weight="700" font-family="Segoe UI, sans-serif">REJECTED (E0501) — slice3_borrow_conflict.esc</text>

  <g font-family="Consolas, monospace" font-size="9.5" fill="#0f172a">
    <text x="400" y="48">1  let buf = create_buffer(64);</text>
    <text x="400" y="72">2  let r = view(buf);</text>
    <text x="400" y="98" fill="#b91c1c" font-weight="700">3  let w = edit(buf);</text>
    <text x="400" y="124">4  write(w, "oops");</text>
    <text x="400" y="148">5  print(r);</text>
    <text x="400" y="172" fill="#64748b">6  // never reaches VM</text>
  </g>
  <!-- r borrow bar spans lines 2..5! -->
  <rect x="606" y="61" width="18" height="92" rx="9" fill="#0ea5e9" opacity="0.22" stroke="#0284c7" stroke-width="1.4"/>
  <circle cx="615" cy="69" r="3.5" fill="#0284c7"/>
  <circle cx="615" cy="145" r="3.5" fill="#0284c7"/>

  <!-- w borrow bar overlaps at line 3! -->
  <rect x="632" y="88" width="18" height="40" rx="9" fill="#ef4444" opacity="0.28" stroke="#dc2626" stroke-width="1.6"/>
  <circle cx="641" cy="96" r="3.5" fill="#dc2626"/>
  <circle cx="641" cy="121" r="3.5" fill="#dc2626"/>

  <!-- Conflict highlight -->
  <rect x="602" y="85" width="52" height="22" rx="4" fill="none" stroke="#dc2626" stroke-width="1.8" stroke-dasharray="3,2"/>
  <text x="660" y="99" fill="#b91c1c" font-size="8.5" font-weight="700" font-family="Segoe UI, sans-serif">OVERLAP! E0501</text>
  <text x="660" y="148" fill="#0369a1" font-size="8.2" font-weight="600" font-family="Segoe UI, sans-serif">r still live here</text>
</svg>
`;

const svgHeapTimeline = `
<svg viewBox="0 0 760 124" width="100%" xmlns="http://www.w3.org/2000/svg" style="display:block;">
  <rect x="2" y="4" width="756" height="116" rx="8" fill="#f8fafc" stroke="#e2e8f0"/>
  <!-- Step headers -->
  <g font-family="Consolas, monospace" font-size="8.5" fill="#64748b" text-anchor="middle">
    <text x="120" y="22">Step 0</text>
    <text x="195" y="22">Step 1-2</text>
    <text x="275" y="22">Step 3</text>
    <text x="355" y="22">Step 4</text>
    <text x="435" y="22">Step 5</text>
    <text x="515" y="22">Step 6</text>
    <text x="595" y="22">Step 7</text>
    <text x="685" y="22">Step 8 (Exit)</text>
  </g>
  <line x1="90" y1="28" x2="740" y2="28" stroke="#cbd5e1"/>

  <!-- Row 1: Heap #1 Buffer(cap=64) -->
  <text x="12" y="54" fill="#0f172a" font-size="9" font-weight="700" font-family="Consolas, monospace">Addr #1</text>
  <text x="12" y="66" fill="#64748b" font-size="7.8" font-family="Segoe UI, sans-serif">Buffer(64)</text>
  <rect x="96" y="40" width="590" height="24" rx="5" fill="#dcfce7" stroke="#16a34a" stroke-width="1.3"/>
  <text x="120" y="55" text-anchor="middle" fill="#166534" font-size="8.3" font-weight="700" font-family="Consolas, monospace">ALLOC</text>
  <text x="195" y="55" text-anchor="middle" fill="#0369a1" font-size="8.3" font-family="Consolas, monospace">READ r1,r2</text>
  <text x="435" y="55" text-anchor="middle" fill="#c2410c" font-size="8.3" font-weight="700" font-family="Consolas, monospace">WRITE "hello"</text>
  <text x="595" y="55" text-anchor="middle" fill="#0369a1" font-size="8.3" font-family="Consolas, monospace">READ consume</text>
  <rect x="652" y="40" width="76" height="24" rx="5" fill="#fee2e2" stroke="#dc2626" stroke-width="1.3"/>
  <text x="690" y="55" text-anchor="middle" fill="#991b1b" font-size="8.3" font-weight="700" font-family="Consolas, monospace">FREE #1 ✓</text>

  <!-- Row 2: Heap #2 string("hello") -->
  <text x="12" y="92" fill="#0f172a" font-size="9" font-weight="700" font-family="Consolas, monospace">Addr #2</text>
  <text x="12" y="104" fill="#64748b" font-size="7.8" font-family="Segoe UI, sans-serif">temp str</text>
  <rect x="248" y="78" width="268" height="24" rx="5" fill="#e0f2fe" stroke="#0284c7" stroke-width="1.3"/>
  <text x="275" y="93" text-anchor="middle" fill="#0369a1" font-size="8.3" font-weight="700" font-family="Consolas, monospace">ALLOC</text>
  <text x="355" y="93" text-anchor="middle" fill="#0369a1" font-size="8.3" font-family="Consolas, monospace">READ "hello"</text>
  <rect x="480" y="78" width="74" height="24" rx="5" fill="#fee2e2" stroke="#dc2626" stroke-width="1.3"/>
  <text x="517" y="93" text-anchor="middle" fill="#991b1b" font-size="8.3" font-weight="700" font-family="Consolas, monospace">FREE #2 ✓</text>

  <!-- Summary pill -->
  <rect x="572" y="80" width="166" height="22" rx="11" fill="#15803d"/>
  <text x="655" y="94" text-anchor="middle" fill="#ffffff" font-size="8.5" font-weight="700" font-family="Segoe UI, sans-serif">live_at_exit = 0 · isFreed OK</text>
</svg>
`;

const html = `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<title>Escrow — Compiler Architecture &amp; User Guide</title>
<style>
  @page {
    size: A4;
    margin: 11mm 12mm 11mm 12mm;
  }

  * { box-sizing: border-box; }
  html, body {
    margin: 0;
    padding: 0;
    color: #0f172a;
    background: #ffffff;
    font-family: "Segoe UI", -apple-system, BlinkMacSystemFont, Roboto, Helvetica, Arial, sans-serif;
    font-size: 8.5pt;
    line-height: 1.40;
    -webkit-print-color-adjust: exact;
    print-color-adjust: exact;
  }

  .page {
    page-break-after: always;
    position: relative;
    min-height: 271mm;
    display: flex;
    flex-direction: column;
  }
  .page:last-child { page-break-after: auto; }

  .page-body { flex: 1; }

  .page-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    border-bottom: 1.5px solid #e2e8f0;
    padding-bottom: 4px;
    margin-bottom: 10px;
    font-size: 7.5pt;
    color: #64748b;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .page-header strong { color: #c2410c; }

  .page-footer {
    border-top: 1px solid #e2e8f0;
    padding-top: 5px;
    margin-top: 10px;
    display: flex;
    justify-content: space-between;
    font-size: 7.5pt;
    color: #64748b;
  }

  /* Cover page */
  .cover-banner {
    background: linear-gradient(135deg, #0f172a 0%, #1e293b 58%, #7c2d12 100%);
    color: #ffffff;
    border-radius: 12px;
    padding: 30px 32px 26px 32px;
    margin-bottom: 18px;
  }
  .cover-kicker {
    display: inline-block;
    background: rgba(234, 88, 12, 0.25);
    border: 1px solid rgba(251, 146, 60, 0.6);
    color: #fed7aa;
    font-size: 8.2pt;
    font-weight: 700;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    padding: 3px 10px;
    border-radius: 999px;
    margin-bottom: 12px;
  }
  .cover-title {
    font-size: 29pt;
    font-weight: 800;
    margin: 0 0 8px 0;
    letter-spacing: -0.02em;
    line-height: 1.1;
  }
  .cover-subtitle {
    font-size: 11.5pt;
    color: #cbd5e1;
    margin: 0 0 18px 0;
    max-width: 92%;
    line-height: 1.45;
  }
  .cover-meta {
    display: flex;
    gap: 18px;
    font-size: 8.3pt;
    color: #e2e8f0;
    border-top: 1px solid rgba(255,255,255,0.16);
    padding-top: 12px;
  }
  .cover-meta span strong { color: #fdba74; }

  h1 {
    font-size: 14.5pt;
    font-weight: 800;
    color: #0f172a;
    margin: 0 0 6px 0;
    letter-spacing: -0.015em;
  }
  h2 {
    font-size: 10.2pt;
    font-weight: 700;
    color: #1e293b;
    margin: 10px 0 5px 0;
    border-left: 3.5px solid #ea580c;
    padding-left: 8px;
  }
  h3 {
    font-size: 9pt;
    font-weight: 700;
    color: #334155;
    margin: 7px 0 3px 0;
  }
  p { margin: 0 0 6px 0; color: #334155; }
  ul, ol { margin: 3px 0 7px 0; padding-left: 16px; color: #334155; }
  li { margin-bottom: 2.5px; }

  code {
    font-family: "Cascadia Code", "Consolas", "Courier New", monospace;
    font-size: 7.7pt;
    background: #f1f5f9;
    color: #0f172a;
    padding: 0.5px 3.5px;
    border-radius: 3px;
  }

  pre {
    font-family: "Cascadia Code", "Consolas", "Courier New", monospace;
    font-size: 6.45pt;
    line-height: 1.34;
    background: #0f172a;
    color: #e2e8f0;
    padding: 7px 9px;
    border-radius: 6px;
    margin: 4px 0 8px 0;
    overflow-x: hidden;
    white-space: pre;
    break-inside: avoid;
  }
  pre.light {
    background: #f8fafc;
    color: #0f172a;
    border: 1px solid #cbd5e1;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  pre.err-box {
    background: #fef2f2;
    color: #7f1d1d;
    border: 1px solid #fca5a5;
    border-left: 4px solid #dc2626;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .grid-2 {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 12px;
    margin: 8px 0;
  }
  .grid-3 {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) minmax(0, 1fr);
    gap: 10px;
    margin: 8px 0;
  }
  .grid-60-40 {
    display: grid;
    grid-template-columns: minmax(0, 1.18fr) minmax(0, 1fr);
    gap: 12px;
    align-items: start;
    margin: 8px 0;
  }
  .grid-2 > *, .grid-3 > *, .grid-60-40 > * { min-width: 0; }

  .card {
    background: #f8fafc;
    border: 1px solid #e2e8f0;
    border-radius: 8px;
    padding: 10px 12px;
    break-inside: avoid;
  }
  .card.accent {
    background: #fff7ed;
    border-color: #fed7aa;
  }
  .card.teal {
    background: #f0fdfa;
    border-color: #99f6e4;
  }
  .card.green {
    background: #f0fdf4;
    border-color: #bbf7d0;
  }
  .card-title {
    font-size: 9.2pt;
    font-weight: 700;
    color: #0f172a;
    margin: 0 0 5px 0;
  }

  .callout {
    background: #fff7ed;
    border-left: 4px solid #ea580c;
    border-radius: 0 7px 7px 0;
    padding: 9px 12px;
    margin: 8px 0 10px 0;
    font-size: 9pt;
    color: #431407;
    break-inside: avoid;
  }
  .callout strong { color: #9a3412; }

  .figure {
    border: 1px solid #e2e8f0;
    border-radius: 8px;
    padding: 8px 10px 6px 10px;
    background: #ffffff;
    margin: 8px 0 10px 0;
    break-inside: avoid;
  }
  .figure-caption {
    font-size: 8.1pt;
    color: #64748b;
    margin-top: 5px;
    text-align: center;
  }
  .figure-caption strong { color: #334155; }

  table {
    width: 100%;
    border-collapse: collapse;
    margin: 5px 0 8px 0;
    font-size: 7.8pt;
    break-inside: avoid;
  }
  th {
    background: #1e293b;
    color: #ffffff;
    text-align: left;
    padding: 4.5px 6px;
    font-weight: 600;
  }
  th code {
    background: rgba(255, 255, 255, 0.16);
    color: #ffffff;
  }
  td {
    border-bottom: 1px solid #e2e8f0;
    padding: 4px 6px;
    vertical-align: top;
    color: #1e293b;
  }
  tr:nth-child(even) td { background: #f8fafc; }

  .badge {
    display: inline-block;
    padding: 1px 6px;
    border-radius: 999px;
    font-size: 7.5pt;
    font-weight: 700;
    font-family: "Cascadia Code", "Consolas", monospace;
  }
  .b-copy { background: #dcfce7; color: #166534; }
  .b-move { background: #fee2e2; color: #991b1b; }
  .b-ref  { background: #e0f2fe; color: #075985; }
  .b-err  { background: #fef2f2; color: #b91c1c; border: 1px solid #fca5a5; }
  .b-ice  { background: #1e293b; color: #fbbf24; }

  .toc-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px 16px;
    margin-top: 8px;
  }
  .toc-item {
    display: flex;
    justify-content: space-between;
    border-bottom: 1px dotted #cbd5e1;
    padding-bottom: 3px;
    font-size: 8.8pt;
  }
  .toc-item span:first-child { font-weight: 600; color: #1e293b; }
  .toc-item span:last-child { font-family: "Consolas", monospace; color: #c2410c; font-weight: 700; }
</style>
</head>
<body>

<!-- ==================== PAGE 1: COVER & VISION ==================== -->
<div class="page">
  <div class="page-body">
    <div class="cover-banner">
      <div class="cover-kicker">Compiler Architecture &amp; User Field Guide</div>
      <h1 class="cover-title" style="color:#ffffff;">Escrow</h1>
      <p class="cover-subtitle">
        A transparent teaching compiler and interpreter for understanding how Rust-style
        ownership, move semantics, drop flags, and Non-Lexical Lifetimes (NLL) work under
        the hood—from source code all the way to native Cranelift x86-64 executables.
      </p>
      <div class="cover-meta">
        <span><strong>Branch:</strong> full-implementation</span>
        <span><strong>Pipeline:</strong> 5 Stages + Native x86-64</span>
        <span><strong>Backend:</strong> Interpreter + Cranelift</span>
        <span><strong>Suite:</strong> 39 Passing Tests</span>
      </div>
    </div>

    <h2>Why Escrow Exists: The Core Vision</h2>
    <p>
      Most developers meet Rust's borrow checker as a black box: you write familiar-looking code,
      and the compiler rejects it with a cryptic message about lifetimes or moves. Escrow flips
      that experience inside out. Its surface syntax looks like Python or TypeScript, while its
      middle stages faithfully reproduce the exact reasoning behind <code>rustc</code>'s Mid-Level
      IR (MIR), move analysis, drop elaboration, and Non-Lexical Lifetimes—and print every step on demand.
    </p>

    <div class="grid-3">
      <div class="card accent">
        <div class="card-title">1. Single-Owner Cleanup</div>
        <p style="margin:0;font-size:8.6pt;">
          Every heap value (<code>Buffer</code>, <code>string</code>, <code>struct</code>) has
          exactly one owner. Escrow inserts deterministic <code>free</code> instructions at scope
          exits—no garbage collector, no manual <code>free()</code>.
        </p>
      </div>
      <div class="card teal">
        <div class="card-title">2. Path-Sensitive Checking</div>
        <p style="margin:0;font-size:8.6pt;">
          Ownership and borrow rules never run on raw syntax trees. Escrow lowers functions into a
          flat Control-Flow Graph (CFG) so branches, early returns, and loops are analyzed along
          every possible execution path.
        </p>
      </div>
      <div class="card green">
        <div class="card-title">3. Soundness Proven at Runtime</div>
        <p style="margin:0;font-size:8.6pt;">
          Stage 5 executes the verified CFG against a simulated heap with <code>is_freed</code>
          checks. Any accepted program hitting use-after-free, double-free, or a leak triggers an
          <strong>Internal Compiler Error (ICE)</strong>.
        </p>
      </div>
    </div>

    <h2>30-Second Quick Start</h2>
    <p>Build Escrow with Cargo and inspect the flagship walkthrough program (<code>examples/demo.esc</code>):</p>
    <pre># 1. Build and run all 39 tests (27 borrowck/VM + 12 native x86-64 differential .exe tests)
cargo test

# 2. Run the demo with full CFG, 3-pass Borrow Checker trace, and Simulated Heap log
cargo run -- examples/demo.esc --dump-cfg --trace-audit --trace-heap

# 3. Compile to a real standalone native executable via Cranelift &amp; inspect CLIF / x86-64 ASM
cargo run -- examples/demo.esc --build demo.exe --dump-clif --dump-asm</pre>

    <div class="card" style="margin-top:10px;">
      <div class="card-title">Inside This Guide</div>
      <div class="toc-grid">
        <div class="toc-item"><span>1. Vision &amp; 30-Second Quick Start</span><span>p. 1</span></div>
        <div class="toc-item"><span>5. Inside Stage 4: Moves, Liveness &amp; NLL</span><span>p. 5</span></div>
        <div class="toc-item"><span>2. 5-Stage Pipeline &amp; Repo Anatomy</span><span>p. 2</span></div>
        <div class="toc-item"><span>6. Live Trace Walkthroughs &amp; Diagnostics</span><span>p. 6</span></div>
        <div class="toc-item"><span>3. Surface Language, Types &amp; Desugaring</span><span>p. 3</span></div>
        <div class="toc-item"><span>7. Stage 5 Heap VM &amp; CLI Reference</span><span>p. 7</span></div>
        <div class="toc-item"><span>4. Stage 3 CFG IR &amp; Drop Elaboration</span><span>p. 4</span></div>
        <div class="toc-item"><span>8. Error Catalog, Rust Map &amp; Extending</span><span>p. 8</span></div>
      </div>
    </div>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 1 of 8</span>
  </div>
</div>

<!-- ==================== PAGE 2: PIPELINE & REPO ANATOMY ==================== -->
<div class="page">
  <div class="page-header">
    <span><strong>Chapter 2</strong> · Architecture &amp; Pipeline</span>
    <span>Escrow User Guide</span>
  </div>
  <div class="page-body">
    <h1>The 5-Stage Inspectable Pipeline</h1>
    <p>
      Escrow is organized as five strictly separated compiler stages wired together in
      <code>src/lib.rs</code>. Rather than mutating pointer graphs or wrestling with host-language
      lifetimes, every stage communicates through flat integer IDs (<code>NodeId</code>,
      <code>StructId</code>, <code>FnId</code>, <code>VarId</code>, <code>BlockId</code>) and
      clean side tables. Every stage boundary has a dedicated CLI dump flag.
    </p>

    <div class="figure">
      ${svgPipeline}
      <div class="figure-caption">
        <strong>Figure 1:</strong> Dataflow across Escrow's five stages, showing module boundaries, intermediate representations, and live inspection hooks.
      </div>
    </div>

    <h2>Repository Map &amp; Real Rust Counterparts</h2>
    <p>
      Every module in <code>src/</code> has a single well-defined job and mirrors a real subsystem inside <code>rustc</code>:
    </p>
    <table>
      <thead>
        <tr>
          <th style="width:23%;">Path</th>
          <th style="width:15%;">Stage</th>
          <th style="width:37%;">Responsibility</th>
          <th style="width:25%;">Real Rust Counterpart</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <td><code>src/main.rs</code>, <code>src/lib.rs</code></td>
          <td>Driver</td>
          <td>CLI flag parsing, pipeline orchestration, JSON bundle exporter.</td>
          <td><code>rustc_driver</code></td>
        </tr>
        <tr>
          <td><code>src/diag.rs</code></td>
          <td>Shared</td>
          <td>Multi-file <code>SourceMap</code>, byte <code>Span</code>s, sorted multi-label error renderer.</td>
          <td><code>rustc_span</code>, <code>rustc_errors</code></td>
        </tr>
        <tr>
          <td><code>src/frontend/</code></td>
          <td>Stage 1</td>
          <td>Lexer, recursive-descent parser, immutable <code>AstProgram</code>, module <code>import</code> DAG with cycle detection.</td>
          <td><code>rustc_lexer</code>, <code>rustc_parse</code>, <code>rustc_ast</code></td>
        </tr>
        <tr>
          <td><code>src/sema/</code></td>
          <td>Stage 2</td>
          <td>Desugars <code>for</code>, <code>+=</code>, <code>x.m()</code> into <code>CoreTree</code>; resolves scopes &amp; types into <code>TypeMap</code>.</td>
          <td><code>rustc_ast_lowering</code>, <code>rustc_hir_typeck</code></td>
        </tr>
        <tr>
          <td><code>src/cfg/</code></td>
          <td>Stage 3</td>
          <td>Flattens expressions into temporaries &amp; <code>BasicBlock</code>s, emits LIFO <code>Free</code> + <code>StorageDead</code>, text/DOT/JSON dumpers.</td>
          <td><code>rustc_mir_build</code>, <code>rustc_middle::mir</code></td>
        </tr>
        <tr>
          <td><code>src/borrowck/</code></td>
          <td>Stage 4</td>
          <td>Pass 1 Move Analysis, Pass 1.5 Drop Elaboration, Pass 2 Backward Liveness, Pass 3 Forward Access Audit &amp; provenance.</td>
          <td><code>rustc_borrowck</code> (NLL / Polonius) + <code>elaborate_drops</code></td>
        </tr>
        <tr>
          <td><code>src/interp/</code></td>
          <td>Stage 5a</td>
          <td>Executes verified CFGs on stack frames with drop flags + <code>SimulatedHeap</code> enforcing <code>is_freed</code> &amp; leak ICEs.</td>
          <td><strong>Miri</strong> (MIR interpreter)</td>
        </tr>
        <tr>
          <td><code>src/codegen/</code></td>
          <td>Stage 5b</td>
          <td>C-ABI struct layout, Cranelift IR &amp; native <code>.obj</code> emitter, embedded <code>escrow_rt.c</code>, linker → standalone <code>.exe</code>.</td>
          <td><code>rustc_codegen_cranelift</code></td>
        </tr>
      </tbody>
    </table>

    <div class="callout">
      <strong>Design Philosophy — "Easy-Mode Rust":</strong> Escrow deliberately avoids self-referential
      structs, lifetime parameters on AST nodes, and macro magic. All AST/CFG nodes live in flat
      <code>Vec</code>s indexed by typed integer IDs, making the entire codebase (~2,500 lines) easy
      to read top-to-bottom even if you are still learning Rust.
    </div>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 2 of 8</span>
  </div>
</div>

<!-- ==================== PAGE 3: SURFACE LANGUAGE & TYPES ==================== -->
<div class="page">
  <div class="page-header">
    <span><strong>Chapter 3</strong> · Language, Types &amp; Desugaring</span>
    <span>Escrow User Guide</span>
  </div>
  <div class="page-body">
    <h1>Surface Language &amp; Ownership Type System</h1>
    <p>
      Escrow's syntax keeps ceremony low so ownership rules stand in full spotlight. Every type
      carries two key compile-time flags recorded in Stage 2's <code>TypeMap</code>:
      <code>isCopyable</code> (copy vs. move) and <code>needsDrop</code> (whether scope exit must emit <code>free</code>).
    </p>

    <table>
      <thead>
        <tr>
          <th style="width:20%;">Type</th>
          <th style="width:12%;">Copyable</th>
          <th style="width:12%;">Needs Drop</th>
          <th style="width:56%;">Semantics on Assignment, Function Calls &amp; Scope Exit</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <td><code>int</code>, <code>bool</code>, <code>void</code></td>
          <td><span class="badge b-copy">true</span></td>
          <td><code>false</code></td>
          <td>Stack primitives. Assignment and calls emit <code>copy</code>; original stays <code>Alive</code>.</td>
        </tr>
        <tr>
          <td><code>View&lt;T&gt;</code></td>
          <td><span class="badge b-copy">true</span></td>
          <td><code>false</code></td>
          <td>Shared read-only reference created via <code>view(x)</code>. Multiple readers allowed; copying propagates loan provenance to the new variable.</td>
        </tr>
        <tr>
          <td><code>Edit&lt;T&gt;</code></td>
          <td><span class="badge b-move">false</span></td>
          <td><code>false</code></td>
          <td>Exclusive read/write reference created via <code>edit(x)</code>. Move-only (never aliased); moving transfers loan provenance to the destination.</td>
        </tr>
        <tr>
          <td><code>Buffer</code>, <code>string</code></td>
          <td><span class="badge b-move">false</span></td>
          <td><code>true</code></td>
          <td>Heap-backed owned values. Assignment/passing emits <code>move</code>, invalidating the source. Scope exit emits deterministic <code>free</code>.</td>
        </tr>
        <tr>
          <td><code>struct Name</code></td>
          <td><span class="badge b-move">false</span></td>
          <td><code>true</code></td>
          <td>Heap-backed owned record. Freeing a struct recursively frees all owned fields inside it (deterministic nested drop).</td>
        </tr>
      </tbody>
    </table>

    <div class="grid-2">
      <div>
        <h2>Target Walkthrough (<code>examples/demo.esc</code>)</h2>
        <pre class="light" style="font-size:6.5pt;line-height:1.32;">${escHtml(demoSource)}</pre>
      </div>
      <div>
        <h2>Built-In Operations</h2>
        <table>
          <thead><tr><th>Built-in</th><th>Behavior</th></tr></thead>
          <tbody>
            <tr><td><code>create_buffer(n)</code></td><td>Allocates heap <code>Buffer</code> of capacity <code>n</code>.</td></tr>
            <tr><td><code>view(x)</code> / <code>edit(x)</code></td><td>Creates <code>View&lt;T&gt;</code> or <code>Edit&lt;T&gt;</code> borrow of local <code>x</code>.</td></tr>
            <tr><td><code>write(w, s)</code></td><td>Appends <code>string</code> into <code>Edit&lt;Buffer&gt;</code> via <code>Mutate</code>.</td></tr>
            <tr><td><code>set(w, v)</code></td><td>Replaces <code>*w</code> with <code>v</code> (frees old heap value).</td></tr>
            <tr><td><code>read(r)</code></td><td>Reads copyable value through <code>View&lt;T&gt;</code>/<code>Edit&lt;T&gt;</code>.</td></tr>
            <tr><td><code>print(x)</code>, <code>len(x)</code></td><td>Non-consuming read/inspect (checks <code>Alive</code> &amp; no active <code>Edit</code>).</td></tr>
            <tr><td><code>assert(cond)</code></td><td>Verifies runtime invariants in tests.</td></tr>
          </tbody>
        </table>
      </div>
    </div>

    <h2>Stage 2 Desugaring &amp; Multi-File Imports</h2>
    <div class="grid-3">
      <div class="card">
        <div class="card-title">Compound Assigns</div>
        <p style="font-size:8.4pt;margin:0;">
          <code>total += i;</code> and <code>c.value += delta;</code> expand directly into
          <code>x = x + e</code> before CFG lowering, keeping Stage 3–5 tiny.
        </p>
      </div>
      <div class="card">
        <div class="card-title">Method Call Sugar</div>
        <p style="font-size:8.4pt;margin:0;">
          <code>w.write("hi")</code> and <code>r.len()</code> desugar to free calls
          <code>write(w, "hi")</code> and <code>len(r)</code> with full type checking.
        </p>
      </div>
      <div class="card">
        <div class="card-title">Range <code>for</code> + Imports</div>
        <p style="font-size:8.4pt;margin:0;">
          <code>for i in 1..6 { ... }</code> lowers to a <code>while</code> loop safe under
          <code>continue;</code>. <code>import mod;</code> resolves a topological DAG and rejects cycles (<code>E0212</code>).
        </p>
      </div>
    </div>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 3 of 8</span>
  </div>
</div>

<!-- ==================== PAGE 4: STAGE 3 CFG & DROP ELABORATION ==================== -->
<div class="page">
  <div class="page-header">
    <span><strong>Chapter 4</strong> · Stage 3 CFG IR &amp; Drop Elaboration</span>
    <span>Escrow User Guide</span>
  </div>
  <div class="page-body">
    <h1>Lowering Code Into a Flowchart (CFG)</h1>
    <p>
      Stage 3 (<code>src/cfg/builder.rs</code>) turns every function in <code>CoreTree</code> into
      a list of <strong>basic blocks</strong> (<code>bb0</code>, <code>bb1</code>, …). Inside a
      basic block, execution flows straight down without jumping; control flow changes only at the
      block's single <strong>terminator</strong> (<code>goto</code>, <code>branch</code>, or <code>return</code>).
      Nested expressions are flattened into named temporaries (<code>t0</code>, <code>t1</code>, …)
      so every ownership transfer is visible as its own explicit instruction.
    </p>

    <h2>CFG Instruction &amp; Operand Format</h2>
    <table>
      <thead>
        <tr>
          <th style="width:27%;">Instruction</th>
          <th style="width:28%;">Text Dump (<code>--dump-cfg</code>)</th>
          <th style="width:45%;">Why It Exists in the IR</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <td><code>AssignConst</code> / <code>Copy</code> / <code>Move</code></td>
          <td><code>x = copy y</code> · <code>x = move y</code></td>
          <td>Makes every duplication vs. ownership transfer explicit on its own line.</td>
        </tr>
        <tr>
          <td><code>BorrowRead</code> / <code>BorrowWrite</code></td>
          <td><code>r = view(x)</code> · <code>w = edit(x)</code></td>
          <td>Birth point of a shared or exclusive loan tracked by Pass 3.</td>
        </tr>
        <tr>
          <td><code>Mutate</code></td>
          <td><code>*w = t3</code> · <code>*w = move t0</code></td>
          <td>Permits writing <em>through</em> an active <code>Edit&lt;T&gt;</code> while rejecting direct owner mutation.</td>
        </tr>
        <tr>
          <td><code>Call</code></td>
          <td><code>t = call f(move a, copy b, read c)</code></td>
          <td>MIR-style <code>CallArg</code> operands make moves/reads visible right at the call site.</td>
        </tr>
        <tr>
          <td><code>Free</code> (unconditional / flagged)</td>
          <td><code>free x</code> · <code>free? x</code></td>
          <td>Compiler-inserted LIFO cleanup at scope exits, early <code>return</code>, <code>break</code>, and overwrites.</td>
        </tr>
        <tr>
          <td><code>StorageDead</code></td>
          <td><code>storage_dead x</code></td>
          <td>Zero-cost scope marker so Pass 3 catches dangling references even for stack <code>int</code>s.</td>
        </tr>
      </tbody>
    </table>

    <h2>Conditional Cleanup: Drop Elaboration &amp; Drop Flags</h2>
    <p>
      A classic compiler puzzle: what happens if a value is moved inside an <code>if</code> branch
      without an <code>else</code>? When the branches rejoin, <code>CfgBuilder</code> alone cannot
      know whether to free <code>buf</code>! Escrow solves this the exact way <code>rustc</code>
      does: Stage 3 emits a provisional <code>free buf</code>, and Stage 4's <strong>Pass 1.5 Drop
      Elaboration</strong> inspects Pass 1's converged state to either keep <code>free</code>
      (definitely <code>Alive</code>), delete it (definitely <code>Moved</code>), or convert it
      into a runtime-guarded <code>free? buf</code> drop flag (<code>MaybeMoved</code>).
    </p>

    <div class="grid-60-40">
      <div class="figure" style="margin:0;">
        ${svgDropFlagCfg}
        <div class="figure-caption">
          <strong>Figure 2:</strong> CFG of <code>maybe_consume(flag)</code> showing <code>buf</code> becoming <code>MaybeMoved</code> at <code>bb3</code>, turning <code>free</code> into <code>free?</code>.
        </div>
      </div>
      <div>
        <div class="card" style="margin-bottom:6px;padding:6px 8px;">
          <div class="card-title">Source (<code>slice2_drop_flag_conditional.esc</code>)</div>
          <pre class="light" style="font-size:6.2pt;line-height:1.28;margin:0;padding:5px 7px;">${escHtml(maybeConsumeSrc)}</pre>
        </div>
        <div class="card accent" style="padding:6px 8px;">
          <div class="card-title">Live <code>--dump-cfg</code> Output</div>
          <pre style="font-size:5.5pt;line-height:1.26;margin:0;padding:5px 7px;">${escHtml(maybeConsumeCfg)}</pre>
        </div>
      </div>
    </div>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 4 of 8</span>
  </div>
</div>

<!-- ==================== PAGE 5: STAGE 4 BORROW CHECKER ==================== -->
<div class="page">
  <div class="page-header">
    <span><strong>Chapter 5</strong> · Stage 4 Borrow Checker (Passes 1, 2 &amp; 3)</span>
    <span>Escrow User Guide</span>
  </div>
  <div class="page-body">
    <h1>How the Borrow Checker Reasons</h1>
    <p>
      Stage 4 (<code>src/borrowck/</code>) is the heart of Escrow. It verifies every function's CFG
      in three fixed-point dataflow passes (plus Drop Elaboration). If any pass reports an error,
      compilation stops immediately—and if <code>--trace-audit</code> is active, Escrow still prints
      the exact per-instruction table flagging the failing point with <code>![pt] ... &lt;&lt; E0xxx</code>.
    </p>

    <div class="grid-60-40">
      <div>
        <h2>Pass 1: Forward Move &amp; Init Analysis</h2>
        <p style="font-size:8.9pt;">
          Propagates each variable's ownership state forward along CFG edges until fixed point.
          Parameters start <code>Alive</code>; locals start <code>Uninit</code>. Moving a non-copyable
          value transitions it to <code>Moved(span)</code>. Where branches join (or a loop back-edge
          re-enters the loop header), states merge via the 5-state join semilattice:
        </p>
        <ul style="font-size:8.6pt;">
          <li><strong>Use-after-move (<code>E0401</code>):</strong> Reading, borrowing, or moving a <code>Moved</code> or <code>MaybeMoved</code> variable is rejected with both the use span and move span.</li>
          <li><strong>Moves inside loops:</strong> On iteration 1, <code>buf</code> enters <code>Alive</code> and exits <code>Moved</code>. The back-edge joins <code>Alive ⊔ Moved = MaybeMoved</code>, rejecting iteration 2—unless the loop re-initializes <code>buf</code> before the back-edge!</li>
          <li><strong>Same-call double-move:</strong> Arguments in <code>pair(buf, buf)</code> are checked left-to-right so passing the same owned variable twice is caught cleanly.</li>
        </ul>

        <h2>Pass 2: Backward Liveness Analysis (NLL)</h2>
        <p style="font-size:8.9pt;">
          Walks the elaborated CFG <em>backward</em> to compute <code>live_before</code> and
          <code>live_after</code> at every program point:
          <code>live_before = (live_after ∖ def) ∪ use</code>.
          This pass emits no errors itself—it pinpoints the exact <strong>last use</strong> of
          every reference so Pass 3 knows the instant a borrow ends.
        </p>
      </div>
      <div class="figure" style="margin:0;">
        ${svgLattice}
        <div class="figure-caption">
          <strong>Figure 3:</strong> Pass 1's 5-state ownership join lattice and how each state drives both move errors and Pass 1.5 Drop Elaboration.
        </div>
      </div>
    </div>

    <h2>Pass 3: Forward Access Audit &amp; Non-Lexical Lifetimes</h2>
    <p style="font-size:8.9pt;">
      Tracks active loans <code>{ holder : kind(target) }</code> forward to fixed point (taking set
      union at merge points). Before auditing instruction <em>p</em>, Pass 3 <strong>prunes every
      loan whose holder is not in <code>live_before[p]</code></strong>. Four clean rules enforce
      Aliasing XOR Mutability and memory safety:
    </p>
    <div class="grid-2" style="margin-top:4px;">
      <div class="card" style="padding:8px 10px;">
        <ul style="margin:0;font-size:8.4pt;">
          <li><strong>Shared vs. Exclusive (<code>E0501</code>):</strong> <code>edit(x)</code> fails if <em>any</em> borrow of <code>x</code> is active; <code>view(x)</code> or reading <code>x</code> fails if an <code>edit</code> borrow is active.</li>
          <li><strong>Owner Freeze (<code>E0403</code> / <code>E0502</code>):</strong> Moving or directly mutating <code>x</code> fails while any borrow is active; writing <em>through</em> <code>w: Edit&lt;T&gt;</code> is allowed.</li>
        </ul>
      </div>
      <div class="card" style="padding:8px 10px;">
        <ul style="margin:0;font-size:8.4pt;">
          <li><strong>Loan Provenance Propagation:</strong> On <code>let r2 = r1</code> (copy) or <code>let w2 = w1</code> (move), loans held by <code>r1</code>/<code>w1</code> propagate to <code>r2</code>/<code>w2</code>—preventing aliasing bypasses.</li>
          <li><strong>No Dangling Refs (<code>E0503</code>):</strong> <code>free x</code>, <code>storage_dead x</code>, or returning a local ref fails if any borrow of <code>x</code> is still live.</li>
        </ul>
      </div>
    </div>

    <div class="figure" style="margin-top:8px;">
      ${svgNllCompare}
      <div class="figure-caption">
        <strong>Figure 4:</strong> Why moving a single line changes the borrow checker's answer: under Non-Lexical Lifetimes, a borrow lasts only until the reference's last future use.
      </div>
    </div>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 5 of 8</span>
  </div>
</div>

<!-- ==================== PAGE 6: LIVE WALKTHROUGHS & DIAGNOSTICS ==================== -->
<div class="page">
  <div class="page-header">
    <span><strong>Chapter 6</strong> · Live Compiler Traces &amp; Diagnostics</span>
    <span>Escrow User Guide</span>
  </div>
  <div class="page-body">
    <h1>Reading Real <code>--trace-audit</code> Output</h1>
    <p>
      Below is the <strong>live, unedited trace</strong> generated by running
      <code>escrow examples/demo.esc --trace-audit</code>. Follow the right-hand
      <code>Active Borrows (P3)</code> column line by line to watch Non-Lexical Lifetimes in motion:
    </p>

    <pre style="font-size:5.85pt;line-height:1.30;padding:7px 8px;">${escHtml(mainAuditTrace)}</pre>

    <div class="grid-3" style="margin-top:4px;">
      <div class="card teal" style="padding:7px 9px;">
        <div class="card-title" style="font-size:8.5pt;">Points [2] → [5]: Readers End</div>
        <p style="font-size:8pt;margin:0;">
          Both <code>r1</code> and <code>r2</code> share <code>buf</code>. At <code>[4]</code>,
          <code>r1</code> leaves <code>Live (P2)</code> and drops out of active borrows. At
          <code>[5]</code>, <code>r2</code> finishes too → <code>{}</code>.
        </p>
      </div>
      <div class="card accent" style="padding:7px 9px;">
        <div class="card-title" style="font-size:8.5pt;">Points [6] → [9]: Writer &amp; Temp</div>
        <p style="font-size:8pt;margin:0;">
          With zero active borrows, <code>[6] w = edit(buf)</code> succeeds. After
          <code>[8] *w = t3</code>, <code>w</code> is dead and <code>[9] free t3</code> drops the
          temporary <code>"hello"</code> string.
        </p>
      </div>
      <div class="card green" style="padding:7px 9px;">
        <div class="card-title" style="font-size:8.5pt;">Point [11]: Ownership Transfer</div>
        <p style="font-size:8pt;margin:0;">
          <code>consume(move buf)</code> marks <code>buf:Moved</code>. Drop Elaboration reports
          <code>drops eliminated: 1</code>—deleting <code>free buf</code> from <code>main</code>!
        </p>
      </div>
    </div>

    <h2>Multi-Span Compiler Diagnostics (Live Output)</h2>
    <p>
      When Escrow rejects a program, <code>src/diag.rs</code> sorts primary and secondary spans into
      top-to-bottom source order and attaches a concise teaching note explaining <em>why</em>:
    </p>

    <h3>1. Shared vs. Exclusive Borrow Conflict (<code>E0501</code>)</h3>
    <pre class="err-box" style="font-size:6.4pt;line-height:1.30;padding:6px 8px;margin-bottom:5px;">${escHtml(conflictRes.stderr)}</pre>

    <h3>2. Use-After-Move (<code>E0401</code>)</h3>
    <pre class="err-box" style="font-size:6.4pt;line-height:1.30;padding:6px 8px;margin-bottom:5px;">${escHtml(uamRes.stderr)}</pre>

    <h3>3. Dangling Reference Escaping an Inner Block (<code>E0503</code>)</h3>
    <pre class="err-box" style="font-size:6.4pt;line-height:1.30;padding:6px 8px;margin-bottom:4px;">${escHtml(danglingRes.stderr)}</pre>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 6 of 8</span>
  </div>
</div>

<!-- ==================== PAGE 7: STAGE 5 HEAP VM & CLI REFERENCE ==================== -->
<div class="page">
  <div class="page-header">
    <span><strong>Chapter 7</strong> · Stage 5 Simulated Heap VM &amp; CLI Reference</span>
    <span>Escrow User Guide</span>
  </div>
  <div class="page-body">
    <h1>Stage 5: Verifying Safety on the Simulated Heap</h1>
    <p>
      Once a program clears Stage 4, Stage 5 (<code>src/interp/vm.rs</code> &amp;
      <code>src/interp/heap.rs</code>) executes its basic blocks directly. Every heap allocation
      receives a unique address (<code>#1</code>, <code>#2</code>, …) and an <code>is_freed</code>
      flag. Every stack slot carries an <code>initialized</code> bit that serves both as the runtime
      drop flag for <code>free?</code> and as a sanity guard.
    </p>

    <div class="figure">
      ${svgHeapTimeline}
      <div class="figure-caption">
        <strong>Figure 5:</strong> Live heap timeline for <code>examples/demo.esc</code> — both allocations (<code>#1 Buffer</code> and temporary <code>#2 "hello"</code>) are freed deterministically before exit.
      </div>
    </div>

    <div class="grid-60-40" style="grid-template-columns: minmax(0, 1.42fr) minmax(0, 0.88fr);">
      <div>
        <h3>Live <code>--trace-heap</code> Output (<code>examples/demo.esc</code>)</h3>
        <pre class="light" style="font-size:5.75pt;line-height:1.28;white-space:pre;padding:6px 8px;">${escHtml(demoHeapTrace)}</pre>
      </div>
      <div class="card accent">
        <div class="card-title">Why Stage 5 Raises ICEs</div>
        <p style="font-size:8.3pt;">
          If a program passes Stage 4 and hits any of these runtime conditions, it is <strong>always
          a bug in Escrow itself</strong>, never a valid user error:
        </p>
        <ul style="font-size:8.2pt;margin-bottom:0;">
          <li><span class="badge b-ice">ICE001</span> Read/write to a freed address or uninitialized slot (use-after-free).</li>
          <li><span class="badge b-ice">ICE002</span> Freeing an already-freed address or unconditional <code>free</code> on moved slot (double-free).</li>
          <li><span class="badge b-ice">ICE003</span> Exiting <code>main</code> with <code>live_at_exit &gt; 0</code> (memory leak).</li>
        </ul>
      </div>
    </div>

    <h2>Complete CLI Flag Reference</h2>
    <p>Invoke via <code>cargo run -- &lt;file.esc&gt; [OPTIONS]</code> or directly with <code>escrow &lt;file.esc&gt; [OPTIONS]</code>:</p>
    <table>
      <thead>
        <tr>
          <th style="width:22%;">Flag</th>
          <th style="width:16%;">Stage(s)</th>
          <th style="width:62%;">What It Produces</th>
        </tr>
      </thead>
      <tbody>
        <tr><td><code>--dump-ast</code></td><td>Stage 1</td><td>Indented immutable syntax tree showing every unique <code>NodeId</code>.</td></tr>
        <tr><td><code>--dump-core</code></td><td>Stage 2</td><td>Desugared <code>CoreTree</code> with resolved <code>VarId</code>s (<code>for</code>/<code>+=</code>/methods expanded).</td></tr>
        <tr><td><code>--dump-types</code></td><td>Stage 2</td><td><code>TypeMap</code> side table listing <code>NodeId</code>, <code>Type</code>, <code>isCopyable</code>, and <code>needsDrop</code>.</td></tr>
        <tr><td><code>--dump-cfg</code></td><td>Stage 3 / 4</td><td>MIR-style textual basic blocks (post-Drop Elaboration, showing <code>free</code> vs. <code>free?</code>).</td></tr>
        <tr><td><code>--dump-dot</code></td><td>Stage 3 / 4</td><td>Styled Graphviz <code>.dot</code> graph ready for <code>dot -Tsvg</code> or <code>dot -Tpng</code>.</td></tr>
        <tr><td><code>--trace-audit</code></td><td>Stage 4</td><td>Aligned per-instruction Pass 1/2/3 table flagging any failing point with <code>![pt] &lt;&lt; E0xxx</code>.</td></tr>
        <tr><td><code>--trace-heap</code></td><td>Stage 5</td><td>Chronological <code>ALLOC</code> / <code>READ</code> / <code>WRITE</code> / <code>FREE</code> log + <code>isFreed</code> summary.</td></tr>
        <tr><td><code>--dump-all</code></td><td>Stages 1–5</td><td>Enables all human-readable inspection dumps in a single run.</td></tr>
        <tr><td><code>--dump-json</code></td><td>Stages 3–5a</td><td>Emits one structured JSON bundle (status, error, stdout, CFG, audit trace, heap stats) for scripts &amp; PDF tools.</td></tr>
        <tr><td><code>--dump-clif</code> / <code>--dump-asm</code></td><td>Stage 5b</td><td>Prints Cranelift IR (CLIF) or disassembled native x86-64/ARM64 machine instructions.</td></tr>
        <tr><td><code>--build &lt;exe&gt;</code> / <code>--emit-obj</code></td><td>Stage 5b</td><td>Compiles via Cranelift to a standalone native executable (linked with <code>escrow_rt.c</code>) or raw <code>.obj</code> file.</td></tr>
        <tr><td><code>--run-native</code> / <code>--debug-heap</code></td><td>Stage 5b</td><td>Builds and runs a native binary directly on CPU (<code>--debug-heap</code> enables native leak/UAF checks).</td></tr>
        <tr><td><code>--check</code> / <code>--opt &lt;lvl&gt;</code></td><td>Stages 1–5b</td><td><code>--check</code> skips execution; <code>--opt none|speed</code> sets Cranelift optimization level.</td></tr>
      </tbody>
    </table>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 7 of 8</span>
  </div>
</div>

<!-- ==================== PAGE 8: ERRORS, RUST MAP & EXTENDING ==================== -->
<div class="page">
  <div class="page-header">
    <span><strong>Chapter 8</strong> · Reference, Real Rust Comparison &amp; Extension Roadmap</span>
    <span>Escrow User Guide</span>
  </div>
  <div class="page-body">
    <h1>Diagnostic Code Catalog</h1>
    <table>
      <thead>
        <tr>
          <th style="width:15%;">Code</th>
          <th style="width:14%;">Stage</th>
          <th style="width:48%;">Condition Detected</th>
          <th style="width:23%;">Rust Equivalent</th>
        </tr>
      </thead>
      <tbody>
        <tr><td><span class="badge b-err">E0101–E0105</span></td><td>Lex</td><td>Unterminated comment/string, bad escape, integer overflow, unexpected character.</td><td>Lexer error</td></tr>
        <tr><td><span class="badge b-err">E0201–E0212</span></td><td>Parse</td><td>Grammar mismatch, invalid assignment target, missing or circular <code>import</code>.</td><td>Parser / module error</td></tr>
        <tr><td><span class="badge b-err">E0301–E0332</span></td><td>Sema</td><td>Type mismatch, undefined symbol, write through <code>View&lt;T&gt;</code> (<code>E0316</code>), partial struct move (<code>E0326</code>), missing return.</td><td><code>E0308</code>, <code>E0594</code>, <code>E0507</code></td></tr>
        <tr><td><span class="badge b-err">E0401</span></td><td>Borrowck P1</td><td>Use of moved or possibly-moved value (straight-line, branch merge, loop, or double-move call).</td><td><code>E0382</code></td></tr>
        <tr><td><span class="badge b-err">E0402</span></td><td>Borrowck P1</td><td>Use of uninitialized or possibly-uninitialized variable.</td><td><code>E0381</code></td></tr>
        <tr><td><span class="badge b-err">E0403</span></td><td>Borrowck P3</td><td>Cannot move out of variable while an active borrow targets it.</td><td><code>E0505</code></td></tr>
        <tr><td><span class="badge b-err">E0501</span></td><td>Borrowck P3</td><td>Shared vs. exclusive borrow overlap, double <code>edit</code>, or reading owner while exclusively borrowed.</td><td><code>E0502</code> / <code>E0499</code></td></tr>
        <tr><td><span class="badge b-err">E0502</span></td><td>Borrowck P3</td><td>Direct mutation of an owner while it is borrowed.</td><td><code>E0506</code></td></tr>
        <tr><td><span class="badge b-err">E0503</span></td><td>Borrowck P3</td><td>Owner dropped or leaves scope while borrowed, or returning reference to a local.</td><td><code>E0597</code> / <code>E0515</code></td></tr>
        <tr><td><span class="badge b-ice">ICE001–003</span></td><td>Interp</td><td>Runtime use-after-free, double-free, or exit memory leak (compiler bug detector).</td><td>Miri UB error</td></tr>
      </tbody>
    </table>

    <h2>Escrow vs. Real Rust (<code>rustc</code>)</h2>
    <table>
      <thead>
        <tr>
          <th style="width:24%;">Mechanism</th>
          <th style="width:38%;">How Escrow Implements It</th>
          <th style="width:38%;">How Real <code>rustc</code> Implements It</th>
        </tr>
      </thead>
      <tbody>
        <tr><td>Mid-level IR</td><td>Flat <code>BasicBlock</code> CFG (<code>src/cfg/ir.rs</code>)</td><td>MIR (<code>rustc_middle::mir</code>)</td></tr>
        <tr><td>Copy vs. Move</td><td><code>Type::is_copyable()</code> flag in <code>TypeMap</code></td><td><code>Copy</code> marker trait</td></tr>
        <tr><td>Conditional Drops</td><td>Pass 1.5 Drop Elaboration → <code>free?</code> + slot drop flag</td><td><code>elaborate_drops</code> MIR pass + stack drop flags</td></tr>
        <tr><td>Borrow Lifetimes</td><td>Backward liveness + forward loan audit + provenance</td><td>NLL constraint solver / Polonius (<code>loan_live_at</code>)</td></tr>
        <tr><td>Struct Granularity</td><td>Whole-variable ownership (partial moves → <code>E0326</code>)</td><td>Per-field MIR place projections (<code>_1.0</code>, <code>_1.1</code>)</td></tr>
        <tr><td>Lifetimes in Types</td><td>Not yet supported (no refs in structs/returns)</td><td>Explicit lifetime parameters (<code>'a</code>) &amp; elision</td></tr>
      </tbody>
    </table>

    <h2>Clean Extension Points (Where to Take Escrow Next)</h2>
    <div class="grid-3">
      <div class="card">
        <div class="card-title">1. Generics &amp; Traits</div>
        <p style="font-size:8.2pt;margin:0;">
          Insert a monomorphization pass between Stage 2 and Stage 3 that stamps out concrete
          <code>CoreFunction</code>s per type tuple. Stages 3, 4, and 5 work unchanged!
        </p>
      </div>
      <div class="card">
        <div class="card-title">2. Partial Struct Borrows</div>
        <p style="font-size:8.2pt;margin:0;">
          Replace <code>VarId</code> in Pass 1 &amp; Pass 3 with <code>Place { root: VarId, fields: Vec&lt;String&gt; }</code>
          to allow disjoint borrows like <code>edit(p.x)</code> alongside <code>view(p.y)</code>.
        </p>
      </div>
      <div class="card">
        <div class="card-title">3. More Native Targets &amp; JIT</div>
        <p style="font-size:8.2pt;margin:0;">
          Cranelift native <code>.obj</code>/<code>.exe</code> codegen is already live behind
          <code>CodegenBackend</code>! Add <code>cranelift-jit</code>, WASM, or LLVM backends with zero changes to Stages 1–4.
        </p>
      </div>
    </div>

    <div class="callout" style="margin-top:8px;">
      <strong>Rebuilding This PDF Guide:</strong> Every trace and diagnostic in this document was
      captured live from <code>target/debug/escrow</code> (demo JSON verified:
      <code>status=${demoJson.status}</code>, <code>allocs=${demoJson.heap.stats.total_allocs}</code>,
      <code>frees=${demoJson.heap.stats.total_frees}</code>). After extending the compiler, simply
      run <code>cargo build &amp;&amp; node docs/build_guide.mjs</code> to regenerate an up-to-date PDF.
    </div>
  </div>
  <div class="page-footer">
    <span>Escrow Compiler &amp; Interpreter — User Field Guide</span>
    <span>Page 8 of 8</span>
  </div>
</div>

</body>
</html>
`;

fs.writeFileSync(HTML_OUT, html, 'utf8');
console.log(`Wrote ${HTML_OUT}`);

const browser = findBrowser();
console.log(`Rendering PDF with ${browser}...`);
const url = pathToFileURL(HTML_OUT).href;
const pdfRes = spawnSync(
  browser,
  [
    '--headless=new',
    '--disable-gpu',
    '--no-sandbox',
    '--no-pdf-header-footer',
    `--print-to-pdf=${PDF_OUT}`,
    url,
  ],
  { cwd: ROOT, encoding: 'utf8' }
);

if (pdfRes.status !== 0 || !fs.existsSync(PDF_OUT)) {
  console.error('PDF generation failed:', pdfRes.stderr || pdfRes.stdout);
  process.exit(1);
}

const sizeKb = (fs.statSync(PDF_OUT).size / 1024).toFixed(1);
console.log(`Successfully generated ${PDF_OUT} (${sizeKb} KB)`);
