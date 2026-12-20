import { icon, extBadgeHtml } from './icons.js';
import { esc, renderDiffRows } from './markdown.js';

function renderOverview(s) {
  const branches = (s.gitBranches || []).map((b) =>
    `<option value="${esc(b.value)}" ${b.selected ? 'selected' : ''}>${esc(b.label)}</option>`
  ).join('');
  const diffTotal = s.totalAdds > 0 || s.totalDels > 0
    ? `<span class="adds">+${s.totalAdds}</span> <span class="dels">-${s.totalDels}</span>`
    : '<span style="color:var(--ok)">Working tree clean</span>';

  return `<div class="explorer-scroll">
    <div class="overview-stack">
      <div class="control-card overview-card">
        <div class="overview-card-head">
          <strong class="overview-card-title">Environment</strong>
          <div style="display:flex;gap:6px;align-items:center">
            ${s.isWorktree ? `<span class="tab-badge" style="color:var(--brand)">worktree</span>` : ''}
            <span class="tab-badge">${esc(s.branch || 'local')}</span>
          </div>
        </div>
        <div class="overview-card-meta">${esc(s.workspaceFull || s.workspace)}</div>
        ${branches ? `<div style="display:flex;gap:8px;align-items:center">
          <span style="font-size:12px;color:var(--faint);flex-shrink:0">Branch</span>
          <select class="control-input" style="flex:1;min-width:0;height:30px;padding:0 10px;font-size:12.5px" data-action="checkout-branch">${branches}</select>
        </div>` : ''}
      </div>

      <div class="control-card overview-card">
        <div class="overview-card-head">
          <strong class="overview-card-title">Context Window</strong>
          <button type="button" class="btn" data-action="compact-context">Compact</button>
        </div>
        <div class="quota-progress" style="height:6px"><span style="width:${Math.min(100, Math.max(0, s.contextPercent || 0))}%"></span></div>
        <div class="overview-card-meta">${esc(s.contextSummary)}</div>
      </div>

      <div class="control-card overview-card">
        <div class="overview-card-head">
          <strong class="overview-card-title">Changes & Review</strong>
          <button type="button" class="btn" data-action="run-review">Run review</button>
        </div>
        <div class="overview-card-meta" style="color:var(--text)">${(s.changedFiles || []).length} files · ${diffTotal}</div>
      </div>

      <div class="control-card overview-card">
        <div class="overview-card-head">
          <strong class="overview-card-title">Wiggle Engine</strong>
          <button type="button" class="btn" data-action="restart-engine">Restart</button>
        </div>
        <div class="overview-card-meta">${esc(s.engineInfo)} · ${esc(s.status)}</div>
      </div>

      ${(s.previewSites || []).length ? `<div class="control-card overview-card">
        <strong class="overview-card-title">Sites & Previews</strong>
        ${s.previewSites.map((p) => `<div style="display:flex;align-items:center;justify-content:space-between;gap:10px;padding:2px 0">
          <span class="overview-card-meta" style="color:var(--text)">${esc(p.label)}</span>
          <button type="button" class="btn" style="flex-shrink:0" data-ext-url="${esc(p.url)}">Open</button>
        </div>`).join('')}
      </div>` : ''}
    </div>
  </div>`;
}

function renderFiles(s) {
  const isHtmlPreview = /\.(html?|svg)$/i.test(s.selectedFilePath || '');
  const preview = s.selectedFilePath
    ? `<div style="border-bottom:1px solid var(--border);background:var(--surface);max-height:48%;display:flex;flex-direction:column">
        <div style="display:flex;align-items:center;gap:6px;padding:6px 10px;border-bottom:1px solid var(--border)">
          <strong style="flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-family:var(--font-mono);font-size:var(--font-size-label)">${esc(s.selectedFilePath)}</strong>
          <button type="button" class="btn" style="min-height:22px;padding:0 8px;margin:0;font-size:var(--font-size-label)" data-action="attach-preview-file">Attach</button>
          ${isHtmlPreview ? `<button type="button" class="btn" style="min-height:22px;padding:0 8px;margin:0;font-size:var(--font-size-label)" data-action="open-external" data-path="${esc(s.selectedFilePath)}" title="Open HTML preview">Open</button>` : ''}
          <button type="button" class="icon-button" data-action="open-in-explorer" data-path="${esc(s.selectedFilePath)}" title="Reveal in Explorer">${icon('externalLink')}</button>
          <button type="button" class="icon-button" data-action="close-file-preview" title="Close preview">${icon('x')}</button>
        </div>
        <pre class="md-pre" style="overflow:auto;flex:1;font-size:var(--font-size-label)"><code>${esc(s.selectedFilePreview)}</code></pre>
      </div>`
    : '';

  return `<div class="files-panel">
    <div class="files-toolbar" style="display:flex;align-items:center;gap:6px;padding:8px 10px;border-bottom:1px solid var(--border)">
      <button type="button" class="icon-button" data-action="navigate-dir-up" title="Up folder">${icon('arrowLeft')}</button>
      <div class="files-search" style="flex:1;display:flex;align-items:center;padding:0 8px;height:28px;border-radius:var(--radius-chrome-control);border:1px solid var(--border);background:var(--surface-2)">
        <input id="file-filter-input" class="control-input" placeholder="Search workspace files..." value="${esc(s.fileFilter)}" style="height:26px;font-size:var(--font-size-ui)" />
      </div>
      <button type="button" class="icon-button files-create-button" data-action="toggle-new-file" title="New file">${icon('filePlus')}</button>
    </div>
    ${s.newFileOpen ? `<div style="display:flex;gap:6px;padding:6px 10px;border-bottom:1px solid var(--border)">
      <input id="new-file-input" class="control-input" placeholder="path/to/new_file.rs" value="${esc(s.newFileName)}" style="flex:1;height:28px;font-size:var(--font-size-ui)" />
      <button type="button" class="btn" style="min-height:28px;margin:0;padding:0 10px" data-action="submit-new-file">Create</button>
    </div>` : ''}
    ${preview}
    <div style="padding:4px 10px;font-size:var(--font-size-label);color:var(--faint);border-bottom:1px solid var(--border);display:flex;justify-content:space-between;align-items:center;gap:8px">
      <span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">/${esc(s.currentRelDir || '')}</span>
      <button type="button" style="border:0;background:none;color:var(--faint);cursor:pointer;font:inherit;flex-shrink:0" data-action="open-in-explorer" data-path="${esc(s.workspaceFull)}">Explorer</button>
    </div>
    <div style="flex:1;overflow-y:auto;padding:6px">
      ${(s.files || []).map((f) => {
        const ext = (f.name || '').split('.').pop();
        return `<button type="button" class="file-row ${f.folder ? 'directory' : 'file'}${s.selectedFilePath === f.relPath ? ' selected' : ''}" draggable="${f.folder ? 'false' : 'true'}" data-action="open-dir-entry" data-path="${esc(f.relPath)}" data-folder="${f.folder ? '1' : '0'}">
          ${extBadgeHtml(ext, f.folder)}
          <span>${esc(f.name)}</span>
          <small style="color:var(--faint);font-size:var(--font-size-caption)">${esc(f.meta)}</small>
        </button>`;
      }).join('') || '<div class="explorer-empty">No matching files.</div>'}
    </div>
  </div>`;
}

function renderTerminal(s) {
  const entries = s.terminalEntries || [];
  return `<div class="terminal-panel">
    <div style="display:flex;align-items:center;gap:5px;padding:7px 10px;border-bottom:1px solid var(--border);flex-wrap:wrap">
      <span class="threads-row-dot${s.ptyRunning ? ' running' : ''}" style="background:${s.ptyRunning ? 'var(--ok,#4ade80)' : 'var(--faint)'}" title="${s.ptyRunning ? 'Interactive ConPTY running' : 'ConPTY idle'}"></span>
      <span style="flex:1;min-width:90px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-family:var(--font-mono);font-size:var(--font-size-label);color:var(--muted)">${esc(s.shellCwd || s.workspaceFull)}</span>
      ${s.ptyRunning ? `<button type="button" class="btn" style="min-height:23px;margin:0;padding:0 7px;color:var(--danger);font-size:var(--font-size-caption)" data-action="pty-ctrl-c" title="Send Ctrl+C">Ctrl+C</button>` : ''}
      <button type="button" class="btn" style="min-height:23px;margin:0;padding:0 7px;font-size:var(--font-size-caption)" data-action="pty-restart" title="Restart shell">Restart</button>
      <button type="button" class="btn" style="min-height:23px;margin:0;padding:0 7px;font-size:var(--font-size-caption)" data-action="pty-quote" title="Quote tail to composer">Quote</button>
      <button type="button" class="btn" style="min-height:23px;margin:0;padding:0 7px;font-size:var(--font-size-caption)" data-action="pty-clear">Clear</button>
      <button type="button" class="icon-button" data-action="open-external-terminal" title="Open external PowerShell">${icon('externalLink')}</button>
    </div>
    <div id="pty-scroll-box" style="flex:1;overflow-y:auto;padding:10px;display:flex;flex-direction:column;gap:10px">
      ${s.ptyOutput
        ? `<pre id="pty-output-pre" class="pty-stream">${esc(s.ptyOutput)}</pre>`
        : '<div class="explorer-empty">Interactive Windows ConPTY shell ready. Type any command below or use <code>! command</code> in the composer.</div>'}
      ${entries.length ? `<details style="margin-top:auto;border-top:1px solid var(--border);padding-top:8px">
        <summary style="cursor:pointer;font-size:var(--font-size-label);color:var(--muted);font-weight:500">Agent tool runs (${entries.length})</summary>
        <div style="margin-top:8px;font-family:var(--font-mono);font-size:var(--font-size-caption)">
          ${entries.map((t) => `<div style="margin-bottom:8px;padding:6px 8px;border:1px solid var(--border);border-radius:6px;background:var(--surface-2)">
            <div style="display:flex;align-items:center;gap:6px;color:var(--text);font-weight:500">
              <span style="color:var(--brand)">$</span>
              <span style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(t.command)}</span>
              <span style="color:${t.failed ? 'var(--danger)' : t.running ? 'var(--brand)' : 'var(--faint)'}">${esc(t.status)}</span>
            </div>
            ${t.output ? `<pre style="margin:4px 0 0;white-space:pre-wrap;word-break:break-word;color:var(--muted);font:inherit;max-height:140px;overflow:auto">${esc(t.output)}</pre>` : ''}
          </div>`).join('')}
        </div>
      </details>` : ''}
    </div>
    <div style="display:flex;align-items:center;gap:6px;padding:8px 10px;border-top:1px solid var(--border)">
      <span style="font-family:var(--font-mono);color:var(--brand)">PS&gt;</span>
      <input id="terminal-cmd-input" class="control-input" placeholder="Run interactive command (Enter send, Ctrl+C interrupt)..." value="${esc(s.shellInput)}" style="flex:1;height:28px;font-family:var(--font-mono);font-size:var(--font-size-ui)" />
      <button type="button" class="btn primary" style="min-height:28px;margin:0;padding:0 12px" data-action="pty-send">Send</button>
    </div>
  </div>`;
}

function renderChanges(s, recentToggleKey = '') {
  const files = s.changedFiles || [];
  const stagedCount = files.filter((f) => f.staged).length;
  const activeTargetShownInline = Boolean(
    s.diffCommentTarget &&
    files.some((cf) => cf.expanded && (cf.diffLines || []).some((ln) => {
      const prefix = ln.kind === 1 ? '+' : ln.kind === 2 ? '-' : '';
      return ln.lineNum > 0 && `${cf.path}:${ln.lineNum} | ${prefix}${ln.text}` === s.diffCommentTarget;
    }))
  );

  return `<div class="changes-panel">
    <div class="changes-head">
      <div class="changes-totals">
        <strong>${files.length} files</strong> ·
        <span class="adds">+${s.totalAdds}</span>
        <span class="dels">-${s.totalDels}</span>
      </div>
      <div style="margin-left:auto;display:flex;align-items:center;gap:4px">
        <button type="button" class="btn${s.diffSplitView ? ' primary' : ''}" style="min-height:24px;margin:0;padding:0 8px;font-size:var(--font-size-caption)" data-action="toggle-diff-split-view" title="Toggle Unified / Split diff">${s.diffSplitView ? 'Split' : 'Unified'}</button>
        <button type="button" class="icon-button" data-action="refresh-changes" title="Refresh git status">${icon('refreshCw')}</button>
      </div>
    </div>
    <div class="changes-filter">
      <input id="changes-filter-input" class="control-input" placeholder="Filter Files" value="${esc(s.changesFilter)}" style="width:100%;height:28px;padding:0 10px;border:1px solid var(--border);background:var(--surface-2);font-size:var(--font-size-ui)" />
    </div>
    ${files.length ? `<div style="display:flex;gap:6px;padding:0 10px 6px">
      <input id="git-commit-input" class="control-input" placeholder="Commit message (${stagedCount} staged)..." style="flex:1;min-width:0;height:28px;padding:0 8px;border:1px solid var(--border);background:var(--surface-2);font-size:var(--font-size-ui)" />
      <button type="button" class="btn${stagedCount ? ' primary' : ''}" style="min-height:28px;margin:0;padding:0 10px;font-size:var(--font-size-label)" data-action="commit-staged" title="git commit -m ...">Commit</button>
    </div>` : ''}
    ${s.diffCommentTarget && !activeTargetShownInline ? `<div class="diff-comment-editor" style="margin:6px 10px;padding:8px;border:1px solid var(--border);border-radius:var(--radius-md);background:var(--surface-2)">
      <div style="font-family:var(--font-mono);font-size:var(--font-size-caption);color:var(--muted);margin-bottom:4px">${esc(s.diffCommentTarget)}</div>
      <textarea id="diff-comment-draft-input" class="control-input" placeholder="Write inline review comment..." style="width:100%;min-height:48px;border:1px solid var(--border);padding:6px 8px;font-size:var(--font-size-ui)">${esc(s.diffCommentDraft)}</textarea>
      <div class="diff-comment-actions" style="margin-top:6px;opacity:1">
        <button type="button" class="btn" style="min-height:24px;margin:0;padding:0 8px" data-action="cancel-diff-comment">Cancel</button>
        <button type="button" class="btn primary" style="min-height:24px;margin:0;padding:0 10px" data-action="save-diff-comment">Add Comment</button>
      </div>
    </div>` : ''}
    <div class="changes-list">
      ${files.map((cf) => `<div class="change-file${cf.expanded ? ' open' : ''}">
        <div class="tool-row-toggle change-file-row" style="display:flex;align-items:center;gap:4px">
          <button type="button" style="flex:1;min-width:0;border:0;background:none;padding:0;text-align:left;cursor:pointer;color:inherit;font:inherit" aria-label="Toggle diff ${esc(cf.name)}" data-action="toggle-changed-file" data-path="${esc(cf.path)}">
            <div class="tool-row-head change-file-head">
              <span class="change-file-caret">${icon(cf.expanded ? 'chevronDown' : 'chevronRight')}</span>
              ${extBadgeHtml(cf.ext, false)}
              <span class="change-file-name">${esc(cf.name)}</span>
              <span class="change-file-dir">${esc(cf.dir)}</span>
              ${cf.staged ? '<span class="tab-badge" style="color:var(--ok,#4ade80)">staged</span>' : ''}
              <span class="adds change-file-stat">+${cf.added}</span>
              <span class="dels change-file-stat">-${cf.removed}</span>
            </div>
          </button>
          <button type="button" class="sidebar-mini-btn" data-action="stage-file" data-path="${esc(cf.path)}" data-stage="${cf.staged ? '0' : '1'}" title="${cf.staged ? 'Unstage file' : 'Stage file'}">${icon(cf.staged ? 'check' : 'plus')}</button>
          <button type="button" class="sidebar-mini-btn" data-action="discard-file" data-path="${esc(cf.path)}" title="Discard changes">${icon('rotateCcw')}</button>
        </div>
        ${cf.expanded ? `<div class="change-file-diff${recentToggleKey === `chg:${cf.path}` ? ' just-opened' : ''}">${renderDiffRows(cf.diffLines, cf.path, s.diffComments || [], s.diffCommentTarget || '', s.diffCommentDraft || '', Boolean(s.diffSplitView))}</div>` : ''}
      </div>`).join('') || '<div class="explorer-empty">No uncommitted changes.</div>'}
      ${(s.diffComments || []).length ? `<div style="margin-top:8px;padding-top:8px;border-top:1px solid var(--border)">
        <div style="font-size:var(--font-size-caption);color:var(--faint);padding:0 4px 4px">Attached diff comments (${s.diffComments.length})</div>
        ${s.diffComments.map((dc) => `<div class="diff-comment">
          <div style="display:flex;justify-content:space-between;font-family:var(--font-mono);font-size:var(--font-size-caption);color:var(--muted)">
            <span>${esc(dc.value)}</span>
            <button type="button" class="btn" style="min-height:20px;margin:0;padding:0 6px" data-action="remove-diff-comment" data-target="${esc(dc.value)}">${icon('x')}</button>
          </div>
          <div class="diff-comment-text">${esc(dc.description)}</div>
        </div>`).join('')}
      </div>` : ''}
    </div>
  </div>`;
}

function renderUsageTab(s) {
  return `<div class="explorer-scroll">
    <div style="display:flex;flex-direction:column;gap:12px">
      <div class="kpi-grid">
        <div class="kpi-tile">
          <span class="kpi-label">Today</span>
          <span class="kpi-val">${esc(s.dailyHoursLabel || '0m')}</span>
        </div>
        <div class="kpi-tile">
          <span class="kpi-label">Streak</span>
          <span class="kpi-val">${s.streakDays || 0}d</span>
        </div>
        <div class="kpi-tile">
          <span class="kpi-label">Quota left</span>
          <span class="kpi-val">${s.usageRemaining >= 0 ? s.usageRemaining + '%' : '∞'}</span>
        </div>
      </div>
      <div class="control-card overview-card">
        <div style="display:flex;align-items:center;justify-content:space-between;margin-bottom:4px">
          <strong style="font-size:var(--font-size-body)">Session Timer</strong>
          <button type="button" class="btn" style="min-height:26px;margin:0;padding:0 10px" data-action="toggle-session-pause">${s.sessionPaused ? 'Resume Timer' : 'Pause Timer'}</button>
        </div>
        <div style="font-size:var(--font-size-label);color:var(--muted)">${esc(s.usageTip)}</div>
      </div>
      <div class="control-card overview-card">
        <strong style="font-size:var(--font-size-ui);display:block;margin-bottom:4px">Weekly Activity (${s.streakDays || 0} days)</strong>
        <div style="display:grid;grid-template-columns:repeat(7,1fr);gap:6px">
          ${(s.weekDays || []).map((d) => `<div style="text-align:center;padding:7px 2px;border-radius:var(--r-sm);background:${d.active ? 'color-mix(in srgb, var(--warn) 18%, transparent)' : 'var(--raised)'};color:${d.active ? 'var(--warning-text)' : 'var(--faint)'};border:1px solid var(--border);font-size:var(--font-size-label)">
            <div style="font-weight:600">${esc(d.label)}</div>
            <div style="font-size:10px;font-variant-numeric:tabular-nums">${d.count}</div>
          </div>`).join('')}
        </div>
      </div>
      <div class="control-card overview-card">
        <div style="display:flex;justify-content:space-between;font-size:var(--font-size-ui)">
          <span>Daily Allowance</span>
          <strong style="font-variant-numeric:tabular-nums">${s.usageUsed || 0} / ${s.usageLimit || 200}</strong>
        </div>
        <div class="quota-progress"><span style="width:${s.usageRemaining >= 0 ? s.usageRemaining : 100}%"></span></div>
      </div>
    </div>
  </div>`;
}

function renderSkillsTab(s) {
  return `<div class="explorer-scroll">
    <div style="display:flex;flex-direction:column;gap:14px">
      <div>
        <strong style="font-size:var(--font-size-ui);display:block;margin-bottom:8px">Slash Commands</strong>
        <div style="display:flex;flex-direction:column;gap:4px">
          ${(s.slashCommands || []).map((c) => `<button type="button" class="slash-item" data-action="pick-slash" data-val="${esc(c.value)}" style="border:1px solid var(--border);background:var(--surface-2)">
            <span class="slash-name">/${esc(c.label)}</span>
            <span class="slash-hint">${esc(c.description)}</span>
          </button>`).join('')}
        </div>
      </div>
      <div>
        <strong style="font-size:var(--font-size-ui);display:block;margin-bottom:8px">Installed Skills (${(s.skills || []).length})</strong>
        <div style="display:flex;flex-direction:column;gap:6px">
          ${(s.skills || []).map((sk) => `<div class="skill-result">
            <div class="skill-result-info">
              <span class="skill-result-name">${esc(sk.name)}</span>
              <span class="skill-result-meta">${esc(sk.description || sk.scope)}</span>
            </div>
            <button type="button" class="btn" style="min-height:24px;margin:0;padding:0 8px" data-action="insert-skill" data-name="${esc(sk.name)}">Insert</button>
          </div>`).join('') || '<div class="explorer-empty">No skills found in workspace.</div>'}
        </div>
      </div>
    </div>
  </div>`;
}

function renderNewTab() {
  const items = [
    { id: 0, label: 'Local browser', sub: 'WebView2 & Google Search', ico: 'globe' },
    { id: 1, label: 'Files', sub: 'Browse workspace tree', ico: 'folder' },
    { id: 2, label: 'Terminal', sub: 'Interactive ConPTY shell', ico: 'terminal' },
    { id: 3, label: 'Changes', sub: 'Git diff & stage review', ico: 'gitBranch' },
    { id: 4, label: 'Usage', sub: 'Daily hours & quota', ico: 'barChart' },
    { id: 5, label: 'Skills', sub: 'Commands & agent skills', ico: 'bookOpen' },
  ];
  return `<div class="new-tab-launcher">
    <div class="new-tab-list">
      ${items.map((it) => `<button type="button" class="new-tab-item" data-action="switch-right-tab" data-id="${it.id}">
        <span class="new-tab-item-ico">${icon(it.ico)}</span>
        <span class="new-tab-item-label">${esc(it.label)}</span>
        <span class="new-tab-item-sub">${esc(it.sub)}</span>
      </button>`).join('')}
    </div>
  </div>`;
}

export function renderLocalBrowserSitesHtml(s, browserState) {
  const sites = s.previewSites || [];
  const activeUrl = (browserState && browserState.url) || '';
  if (!sites.length) return '';
  return sites.map((p) => {
    const active = activeUrl === p.url;
    return `<button type="button" class="local-browser-site-pill${active ? ' active' : ''}" data-action="browser-open-url" data-url="${esc(p.url)}" title="${esc(p.url)}">
      <span>${esc(p.label)}</span>
    </button>`;
  }).join('');
}

export function renderLocalBrowserHomeHtml(s) {
  const presets = [
    { label: 'Google', url: 'https://www.google.com' },
    { label: 'GitHub', url: 'https://github.com' },
    { label: 'localhost:3000', url: 'http://localhost:3000' },
    { label: 'localhost:5173', url: 'http://localhost:5173' },
    { label: 'localhost:8080', url: 'http://localhost:8080' },
  ];
  const detected = s.previewSites || [];
  const mcps = s.mcpServers || [];
  const pwMcp = mcps.find((m) => m.name === 'ai-browser' || m.name === 'playwright');
  const dtMcp = mcps.find((m) => m.name === 'chrome-devtools');

  return `<div class="local-browser-home">
    <div class="control-card overview-card google-home-card">
      <div class="overview-card-head">
        <strong class="overview-card-title" style="font-size:15px;letter-spacing:-0.01em">Google Search</strong>
        <span class="tab-badge">WebView2</span>
      </div>
      <div class="google-search-row">
        <div class="local-browser-addr" style="height:34px;flex:1">
          <input id="local-browser-google-q" type="text" placeholder="Search Google or type a question..." spellcheck="true" autocomplete="off" />
        </div>
        <button type="button" class="btn primary" style="min-height:34px;margin:0;padding:0 14px" data-action="browser-google-search">Search</button>
      </div>
      ${detected.length ? `<div style="display:flex;flex-direction:column;gap:6px;margin-top:4px">
        <span style="font-size:11.5px;color:var(--faint)">Detected local servers &amp; previews</span>
        <div class="local-browser-presets">
          ${detected.map((p) => `<button type="button" class="btn" data-action="browser-open-url" data-url="${esc(p.url)}">${esc(p.label)}</button>`).join('')}
        </div>
      </div>` : ''}
      <div style="display:flex;flex-direction:column;gap:6px;margin-top:4px">
        <span style="font-size:11.5px;color:var(--faint)">Quick launch</span>
        <div class="local-browser-presets">
          ${presets.map((p) => `<button type="button" class="local-browser-site-pill" data-action="browser-open-url" data-url="${esc(p.url)}">${esc(p.label)}</button>`).join('')}
        </div>
      </div>
    </div>

    ${(s.codeChatMode ?? 0) === 1 ? '' : `<div class="control-card overview-card">
      <div class="overview-card-head">
        <strong class="overview-card-title">AI Browser Automation (MCP)</strong>
        <span class="tab-badge" style="color:${pwMcp && pwMcp.enabled ? 'var(--ok)' : 'var(--faint)'}">${pwMcp ? (pwMcp.enabled ? 'Playwright ready' : 'Disabled') : 'Not set'}</span>
      </div>
      <div class="overview-card-meta">Let the AI navigate, click, type, and inspect pages via open-source Playwright MCP or Chrome DevTools MCP. ${s.npxAvailable === false ? 'Install Node.js (npx) to enable local MCP servers.' : ''}</div>
      <div style="display:flex;flex-wrap:wrap;gap:8px;margin-top:4px">
        <button type="button" class="btn" data-action="configure-ai-browser-mcp" data-kind="playwright">${pwMcp ? 'Reconfigure Playwright MCP' : 'Enable Playwright MCP'}</button>
        <button type="button" class="btn" data-action="configure-ai-browser-mcp" data-kind="chrome-devtools">${dtMcp ? 'Reconfigure Chrome DevTools' : 'Add Chrome DevTools MCP'}</button>
      </div>
    </div>

    <details class="local-browser-overview-drawer">
      <summary>Workspace &amp; Engine Overview</summary>
      ${renderOverview(s)}
    </details>`}
  </div>`;
}

function renderLocalBrowser(s, browserState = {}) {
  const url = browserState.url || '';
  const inputVal = browserState.input !== undefined ? browserState.input : url;
  const mobile = Boolean(browserState.mobile);
  const sitesHtml = renderLocalBrowserSitesHtml(s, browserState);

  return `<div id="local-browser-shell" class="local-browser-shell">
    <div class="local-browser-toolbar">
      <div class="local-browser-nav">
        <button type="button" id="lb-back-btn" class="icon-button" data-action="browser-back" ${url ? '' : 'disabled'} title="Back">${icon('arrowLeft')}</button>
        <button type="button" id="lb-fwd-btn" class="icon-button" data-action="browser-forward" ${url ? '' : 'disabled'} title="Forward">${icon('arrowRight')}</button>
        <button type="button" id="lb-reload-btn" class="icon-button" data-action="browser-reload" ${url ? '' : 'disabled'} title="Reload">${icon('refreshCw')}</button>
        <button type="button" id="lb-home-btn" class="icon-button" data-action="browser-home" title="Browser home">${icon('home')}</button>
      </div>
      <div class="local-browser-addr">
        <input id="local-browser-url" type="text" placeholder="Search Google or enter URL (https://..., localhost:3000)" value="${esc(inputVal)}" spellcheck="false" autocomplete="off" />
      </div>
      <button type="button" class="btn" style="min-height:28px;margin:0;padding:0 10px" data-action="browser-go">Go</button>
      <button type="button" id="lb-mobile-btn" class="icon-button" aria-pressed="${mobile ? 'true' : 'false'}" data-action="browser-toggle-mobile" title="Toggle mobile viewport (390px)">${icon('smartphone')}</button>
      <button type="button" id="lb-devtools-btn" class="icon-button" data-action="browser-devtools" ${url ? '' : 'disabled'} title="Browser DevTools">${icon('code')}</button>
      <button type="button" id="lb-ext-btn" class="icon-button" data-action="browser-open-external" ${url ? '' : 'disabled'} title="Open in system browser">${icon('externalLink')}</button>
    </div>
    <div id="local-browser-sites" class="local-browser-sites" style="${sitesHtml ? '' : 'display:none'}">${sitesHtml}</div>
    <div id="local-browser-stage" class="local-browser-stage${mobile ? ' is-mobile' : ''}">
      ${url ? `<div id="local-browser-native-host" style="flex:1;display:flex;align-items:center;justify-content:center;color:var(--faint);font-size:var(--font-size-ui)">Loading ${esc(url)}...</div>` : renderLocalBrowserHomeHtml(s)}
    </div>
  </div>`;
}

export function renderExplorerBody(s, recentToggleKey = '', browserState = {}) {
  if (!s.auxOpen) return '';
  // Chat mode has no file tree, terminal output, diff view, or checkpoints.
  if ((s.codeChatMode ?? 0) === 1 && [1, 2, 3].includes(s.rightTab)) return '';
  switch (s.rightTab) {
    case 0: return renderLocalBrowser(s, browserState);
    case 1: return renderFiles(s);
    case 2: return renderTerminal(s);
    case 3: return renderChanges(s, recentToggleKey);
    case 4: return renderUsageTab(s);
    case 5: return renderSkillsTab(s);
    default: return renderNewTab();
  }
}
