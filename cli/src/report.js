// Human + JSON report rendering.

export function fmtBytes(n) {
  if (n >= 1 << 30) return `${(n / (1 << 30)).toFixed(2)} GB`;
  if (n >= 1 << 20) return `${(n / (1 << 20)).toFixed(1)} MB`;
  if (n >= 1 << 10) return `${(n / (1 << 10)).toFixed(1)} KB`;
  return `${n} B`;
}

const TIER_LABEL = {
  1: '🔴 TIER 1 — PURE CACHE/JUNK (safe, regenerates)',
  2: '🟠 TIER 2 — TEMP / SESSION LEFTOVERS (safe)',
  3: '🟡 TIER 3 — DOWNLOADS / RECENT LARGE FILES (review per item)',
};

export function buildReport({ platform, disk, targets, tempItems, recentFiles }) {
  const byTier = { 1: [], 2: [...tempItems], 3: [] };
  for (const t of targets) {
    if (t.size > 0) byTier[t.tier === 1 ? 1 : t.tier].push(t);
  }
  for (const f of recentFiles) {
    byTier[3].push({
      tier: 3, id: `recent/${f.path}`, path: f.path,
      desc: `Large recent file (created ${f.created.toISOString().slice(0, 10)})`, size: f.size,
    });
  }
  for (const k of [1, 2, 3]) byTier[k].sort((a, b) => b.size - a.size);
  const subtotal = (k) => byTier[k].reduce((s, t) => s + t.size, 0);
  return { platform, disk, tiers: byTier, subtotals: { 1: subtotal(1), 2: subtotal(2), 3: subtotal(3) } };
}

export function renderText(report) {
  const L = [];
  L.push('# 🔍 CleanDrive DIAGNOSTIC — READ ONLY, NOTHING DELETED');
  L.push('');
  if (report.disk) {
    const used = report.disk.total - report.disk.free;
    const pct = report.disk.total ? ((used / report.disk.total) * 100).toFixed(1) : '?';
    L.push(`## 📊 STATUS (${report.platform})`);
    L.push(`Used ${fmtBytes(used)} · Free **${fmtBytes(report.disk.free)}** · Total ${fmtBytes(report.disk.total)} · ${pct}% full`);
    if (report.disk.free < 5 * (1 << 30)) L.push('⚠️  **CRITICAL** — less than 5 GB free.');
    L.push('');
  }
  for (const k of [1, 2, 3]) {
    const items = report.tiers[k];
    L.push(`## ${TIER_LABEL[k]}  — subtotal ${fmtBytes(report.subtotals[k])}`);
    if (!items.length) { L.push('_(nothing found)_'); L.push(''); continue; }
    L.push('| # | Size | Location | What it is |');
    L.push('|---|------|----------|------------|');
    items.forEach((t, i) => {
      L.push(`| ${i + 1} | ${fmtBytes(t.size)} | \`${t.path}\` | ${t.desc}${t.elevated ? ' ⚠️needs-admin' : ''} |`);
    });
    L.push('');
  }
  const grand = report.subtotals[1] + report.subtotals[2];
  L.push('## 💾 FREE-UP SUMMARY');
  L.push(`Tier 1 (caches): **${fmtBytes(report.subtotals[1])}** · Tier 2 (temp): **${fmtBytes(report.subtotals[2])}** · Tier 3 (review): ${fmtBytes(report.subtotals[3])}`);
  L.push(`Safe-to-clean total (tiers 1+2): **${fmtBytes(grand)}**`);
  L.push('');
  L.push('👉 To clean: `cleandrive clean --tier 1` or `--tier 1,2`. Add `--yes` to skip the prompt.');
  return L.join('\n');
}

export function renderJSON(report) {
  return JSON.stringify(report, (k, v) => (v instanceof Date ? v.toISOString() : v), 2);
}
