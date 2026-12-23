import { icon, extBadgeHtml } from './icons.js';
import { esc, renderDiffRows, renderMarkdownDocument } from './markdown.js';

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
          ${isHtmlPreview ? `<button type="button" class="btn" style="min-height:22px;padding:0 8px;margin:0;font-size:var(--font-size-label)" data-action="open-workspace-html" data-path="${esc(s.selectedFilePath)}" title="Open HTML preview">Open</button>` : ''}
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
      <div class="overview-card-meta">Built-in agent browser is ready: the AI opens pages, searches, clicks, types, presses keys, and scrolls right here while the animated Wiggle cursor shows every action (no setup needed). Playwright MCP or Chrome DevTools MCP optionally add external browser sessions. ${s.npxAvailable === false ? 'Install Node.js (npx) to enable local MCP servers.' : ''}</div>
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

function parseCsvRows(csvText, maxRows = 200) {
  const src = String(csvText || '').replace(/\r\n/g, '\n').replace(/\r/g, '\n');
  const rows = [];
  let row = [];
  let cell = '';
  let inQuotes = false;
  let totalNonEmpty = 0;
  const pushRow = (r) => {
    if (!r.some((c) => c.length > 0)) return;
    totalNonEmpty += 1;
    if (rows.length < maxRows) rows.push(r);
  };
  for (let i = 0; i < src.length; i += 1) {
    const ch = src[i];
    if (inQuotes) {
      if (ch === '"') {
        if (src[i + 1] === '"') {
          cell += '"';
          i += 1;
        } else {
          inQuotes = false;
        }
      } else {
        cell += ch;
      }
      continue;
    }
    if (ch === '"') {
      inQuotes = true;
    } else if (ch === ',') {
      row.push(cell.trim());
      cell = '';
    } else if (ch === '\n') {
      row.push(cell.trim());
      pushRow(row);
      row = [];
      cell = '';
    } else {
      cell += ch;
    }
  }
  row.push(cell.trim());
  pushRow(row);
  return {
    rows,
    truncated: totalNonEmpty > maxRows,
    omitted: Math.max(0, totalNonEmpty - maxRows),
  };
}

function renderCsvTableHtml(csvText) {
  const { rows, truncated, omitted } = parseCsvRows(csvText, 200);
  if (!rows.length) return '<div class="explorer-empty">Empty CSV</div>';
  const head = rows[0];
  const colCount = rows.reduce((mx, r) => Math.max(mx, r.length), head.length);
  const padRow = (r) => {
    const out = r.slice();
    while (out.length < colCount) out.push('');
    return out;
  };
  const body = rows.slice(1).map(padRow);
  const noteHtml = truncated
    ? `<div class="artifact-csv-note">Showing first ${rows.length} rows (${omitted} more omitted).</div>`
    : '';
  return `<div class="md-table-wrap" style="margin:12px"><table>
    <thead><tr>${padRow(head).map((c) => `<th>${esc(c)}</th>`).join('')}</tr></thead>
    <tbody>${body.map((r) => `<tr>${r.map((c) => `<td>${esc(c)}</td>`).join('')}</tr>`).join('')}</tbody>
  </table></div>${noteHtml}`;
}

function injectSandboxCsp(html, { allowScripts = false } = {}) {
  const policy = allowScripts
    ? "default-src 'none'; base-uri 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none';"
    : "default-src 'none'; base-uri 'none'; style-src 'unsafe-inline'; img-src data:; form-action 'none';";
  const metaTag = `<meta http-equiv="Content-Security-Policy" content="${policy}">`;
  const raw = String(html || '');
  if (typeof DOMParser !== 'undefined') {
    const doc = new DOMParser().parseFromString(raw, 'text/html');
    let head = doc.head;
    if (!head) {
      head = doc.createElement('head');
      doc.documentElement.insertBefore(head, doc.documentElement.firstChild);
    }
    const meta = doc.createElement('meta');
    meta.setAttribute('http-equiv', 'Content-Security-Policy');
    meta.setAttribute('content', policy);
    head.insertBefore(meta, head.firstChild);
    return `<!doctype html>${doc.documentElement.outerHTML}`;
  }
  // Fallback when DOMParser is unavailable: strip leading BOM/whitespace/comments and
  // prepend the CSP meta tag right after any leading doctype outside comments/rawtext.
  const stripped = raw.replace(/^\uFEFF?(?:\s|<!--[\s\S]*?-->)*/, '');
  const doctypeMatch = stripped.match(/^<!doctype\b[^>]*>/i);
  if (doctypeMatch) {
    return `${doctypeMatch[0]}${metaTag}${stripped.slice(doctypeMatch[0].length)}`;
  }
  return `<!doctype html>${metaTag}${stripped}`;
}

function hashSvgKey(str) {
  let h = 0x811c9dc5;
  const s = String(str ?? '');
  for (let i = 0; i < s.length; i += 1) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, '0');
}

function sanitizeSvgToken(raw, fallback = 'm') {
  const full = String(raw || '');
  const cleaned = full.replace(/[^a-zA-Z0-9_-]/g, '').slice(0, 16) || fallback;
  return `${cleaned}-${hashSvgKey(full || fallback)}`;
}

function wrapSvgTextLines(rawText, maxChars = 28) {
  const out = [];
  for (const line of splitMermaidLabel(rawText)) {
    if (line.length <= maxChars) {
      out.push(line);
      continue;
    }
    const words = line.split(/\s+/);
    let cur = '';
    for (const w of words) {
      if (w.length > maxChars) {
        if (cur) {
          out.push(cur);
          cur = '';
        }
        for (let k = 0; k < w.length; k += maxChars) {
          out.push(w.slice(k, k + maxChars));
        }
        continue;
      }
      const next = cur ? `${cur} ${w}` : w;
      if (next.length > maxChars && cur) {
        out.push(cur);
        cur = w;
      } else {
        cur = next;
      }
    }
    if (cur) out.push(cur);
  }
  return out.length ? out : [''];
}

function splitMermaidLabel(raw) {
  let s = String(raw ?? '').trim();
  if ((s.startsWith('"') && s.endsWith('"')) || (s.startsWith("'") && s.endsWith("'"))) {
    s = s.slice(1, -1);
  }
  return s
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/\\n/g, '\n')
    .split('\n')
    .map((l) => l.trim())
    .filter((l, idx, arr) => l.length > 0 || (arr.length === 1 && idx === 0));
}

function renderSvgTextLines(lines, x, centerY, { fontSize = 12, lineHeight = 16, fill = 'var(--text)', weight = 500, anchor = 'middle' } = {}) {
  const list = lines.length ? lines : [''];
  const startY = centerY - ((list.length - 1) * lineHeight) / 2;
  return `<text x="${x.toFixed(1)}" y="${startY.toFixed(1)}" text-anchor="${anchor}" dominant-baseline="central" font-size="${fontSize}" font-weight="${weight}" fill="${fill}">${list.map((ln, idx) => `<tspan x="${x.toFixed(1)}" dy="${idx === 0 ? 0 : lineHeight}">${esc(ln)}</tspan>`).join('')}</text>`;
}

function parseFlowchartNodeToken(rawToken) {
  const t = String(rawToken || '').trim().replace(/;+$/, '');
  if (!t) return null;
  let m;
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\(\[([\s\S]*)\]\)$/))) return { id: m[1], label: m[2], shape: 'stadium' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\[\(([\s\S]*)\)\]$/))) return { id: m[1], label: m[2], shape: 'cylinder' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\[\[([\s\S]*)\]\]$/))) return { id: m[1], label: m[2], shape: 'sub' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\(\(([\s\S]*)\)\)$/))) return { id: m[1], label: m[2], shape: 'circle' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\{\{([\s\S]*)\}\}$/))) return { id: m[1], label: m[2], shape: 'diamond' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\{([\s\S]*)\}$/))) return { id: m[1], label: m[2], shape: 'diamond' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\(([\s\S]*)\)$/))) return { id: m[1], label: m[2], shape: 'round' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*\[([\s\S]*)\]$/))) return { id: m[1], label: m[2], shape: 'rect' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)\s*>([\s\S]*)\]$/))) return { id: m[1], label: m[2], shape: 'flag' };
  if ((m = t.match(/^([A-Za-z0-9_.-]+)(?::::[A-Za-z0-9_-]+)?$/))) return { id: m[1], label: m[1], shape: 'rect' };
  return null;
}

function splitFlowchartChain(line) {
  const tokens = [];
  let i = 0;
  let buf = '';
  let depthRound = 0;
  let depthSquare = 0;
  let depthCurly = 0;
  let inQuote = false;

  const arrowRe = /^(?:<-->|<==>|<-.->|-->|==>|-\.->|---|===|-\.-|--\s+([^-\n]+?)\s+-->|-\.\s+([^.\n]+?)\s+\.->|==\s+([^=\n]+?)\s+==>|--\s+([^-\n]+?)\s+---)/;

  while (i < line.length) {
    const ch = line[i];
    if (ch === '"' && line[i - 1] !== '\\') {
      inQuote = !inQuote;
      buf += ch;
      i += 1;
      continue;
    }
    if (!inQuote) {
      if (ch === '(') depthRound += 1;
      else if (ch === ')' && depthRound > 0) depthRound -= 1;
      else if (ch === '[') depthSquare += 1;
      else if (ch === ']' && depthSquare > 0) depthSquare -= 1;
      else if (ch === '{') depthCurly += 1;
      else if (ch === '}' && depthCurly > 0) depthCurly -= 1;

      if (depthRound === 0 && depthSquare === 0 && depthCurly === 0) {
        const rest = line.slice(i);
        const m = rest.match(arrowRe);
        if (m) {
          const leftRaw = buf.trim();
          if (leftRaw) tokens.push({ type: 'node', raw: leftRaw });
          const rawOp = m[0];
          let label = (m[1] || m[2] || m[3] || m[4] || '').trim();
          let advance = rawOp.length;
          // Support |label| right after arrow
          const afterOp = line.slice(i + advance);
          const pipeMatch = afterOp.match(/^\s*\|([^|\n]*)\|/);
          if (pipeMatch) {
            label = pipeMatch[1].trim();
            advance += pipeMatch[0].length;
          }
          const style = rawOp.includes('.') ? 'dotted' : rawOp.includes('=') ? 'thick' : 'solid';
          const directed = rawOp.includes('>') || rawOp.startsWith('<');
          tokens.push({ type: 'edge', label, style, directed });
          buf = '';
          i += advance;
          continue;
        }
      }
    }
    buf += ch;
    i += 1;
  }
  const tail = buf.trim();
  if (tail) tokens.push({ type: 'node', raw: tail });
  return tokens;
}

function renderFlowchartSvg(lines, dirRaw, uid) {
  const dir = ['LR', 'RL', 'BT', 'TD', 'TB'].includes(dirRaw) ? dirRaw : 'TD';
  const isHoriz = dir === 'LR' || dir === 'RL';
  const isRev = dir === 'RL' || dir === 'BT';
  const nodes = new Map();
  const nodeOrder = [];
  const edges = [];

  const ensureNode = (raw) => {
    const cleanRaw = raw.replace(/:::[A-Za-z0-9_-]+/g, '').trim();
    const parsed = parseFlowchartNodeToken(cleanRaw);
    if (!parsed) return null;
    if (!nodes.has(parsed.id)) {
      const labelLines = splitMermaidLabel(parsed.label);
      nodes.set(parsed.id, { id: parsed.id, lines: labelLines, shape: parsed.shape });
      nodeOrder.push(parsed.id);
    } else if (parsed.label !== parsed.id) {
      const ex = nodes.get(parsed.id);
      ex.lines = splitMermaidLabel(parsed.label);
      ex.shape = parsed.shape;
    }
    return parsed.id;
  };

  for (const rawLine of lines.slice(1)) {
    const ln = rawLine.trim().replace(/;+$/, '');
    if (!ln || ln.startsWith('%%')) continue;
    if (/^(subgraph|end|style|classDef|class|click|linkStyle|direction|accTitle|accDescr)\b/i.test(ln)) continue;
    const parts = splitFlowchartChain(ln);
    if (!parts.length) continue;
    let prevId = null;
    let pendingEdge = null;
    for (const p of parts) {
      if (p.type === 'node') {
        const nid = ensureNode(p.raw);
        if (!nid) {
          prevId = null;
          pendingEdge = null;
          continue;
        }
        if (prevId && pendingEdge) {
          edges.push({ from: prevId, to: nid, label: pendingEdge.label, style: pendingEdge.style, directed: pendingEdge.directed });
        }
        prevId = nid;
        pendingEdge = null;
      } else if (p.type === 'edge') {
        pendingEdge = p;
      }
    }
  }

  if (!nodeOrder.length) return { ok: false, reason: 'No flowchart nodes found.' };

  // Compute node box dimensions
  for (const id of nodeOrder) {
    const n = nodes.get(id);
    const maxLen = Math.max(4, ...n.lines.map((l) => l.length));
    const baseW = Math.min(220, Math.max(96, maxLen * 7.4 + 34));
    const baseH = Math.max(42, n.lines.length * 16 + 22);
    if (n.shape === 'diamond') {
      n.w = Math.min(230, Math.max(112, baseW * 1.18));
      n.h = Math.max(66, baseH * 1.38);
    } else if (n.shape === 'circle') {
      const sz = Math.min(132, Math.max(62, Math.max(baseW * 0.72, baseH + 14)));
      n.w = sz;
      n.h = sz;
    } else if (n.shape === 'cylinder') {
      n.w = baseW;
      n.h = baseH + 12;
    } else {
      n.w = baseW;
      n.h = baseH;
    }
  }

  // Build adjacency & compute cycle-safe layers (longest path BFS)
  const outAdj = new Map(nodeOrder.map((id) => [id, []]));
  const inDeg = new Map(nodeOrder.map((id) => [id, 0]));
  for (const e of edges) {
    if (e.from !== e.to) {
      outAdj.get(e.from).push(e.to);
      inDeg.set(e.to, (inDeg.get(e.to) || 0) + 1);
    }
  }
  const layer = new Map();
  const queue = nodeOrder.filter((id) => (inDeg.get(id) || 0) === 0);
  if (!queue.length) queue.push(nodeOrder[0]);
  queue.forEach((id) => layer.set(id, 0));
  const visitedCount = new Map();
  const maxLayerCap = Math.max(12, nodeOrder.length);
  while (queue.length) {
    const cur = queue.shift();
    const curL = layer.get(cur) || 0;
    for (const nxt of outAdj.get(cur) || []) {
      const visits = (visitedCount.get(`${cur}->${nxt}`) || 0) + 1;
      visitedCount.set(`${cur}->${nxt}`, visits);
      if (visits > 2) continue;
      const cand = Math.min(maxLayerCap, curL + 1);
      if (!layer.has(nxt) || (cand > layer.get(nxt) && cand < maxLayerCap)) {
        layer.set(nxt, cand);
        queue.push(nxt);
      }
    }
  }
  for (const id of nodeOrder) {
    if (!layer.has(id)) layer.set(id, 0);
  }

  const layers = new Map();
  let maxL = 0;
  for (const id of nodeOrder) {
    const l = layer.get(id) || 0;
    maxL = Math.max(maxL, l);
    if (!layers.has(l)) layers.set(l, []);
    layers.get(l).push(id);
  }

  const pad = 34;
  const rankGap = isHoriz ? 68 : 56;
  const nodeGap = isHoriz ? 34 : 38;
  const rankIndices = Array.from({ length: maxL + 1 }, (_, idx) => (isRev ? maxL - idx : idx));

  let maxCrossSpan = 0;
  const rankCrossSpans = new Map();
  const rankPrimarySizes = new Map();
  for (const rIdx of rankIndices) {
    const ids = layers.get(rIdx) || [];
    const cross = ids.reduce((sum, id, k) => sum + (isHoriz ? nodes.get(id).h : nodes.get(id).w) + (k > 0 ? nodeGap : 0), 0);
    const prim = ids.reduce((mx, id) => Math.max(mx, isHoriz ? nodes.get(id).w : nodes.get(id).h), 0);
    rankCrossSpans.set(rIdx, cross);
    rankPrimarySizes.set(rIdx, prim);
    maxCrossSpan = Math.max(maxCrossSpan, cross);
  }

  let cursor = pad;
  for (const rIdx of rankIndices) {
    const ids = layers.get(rIdx) || [];
    if (!ids.length) continue;
    const primSize = rankPrimarySizes.get(rIdx);
    const crossSpan = rankCrossSpans.get(rIdx);
    let crossCursor = pad + (maxCrossSpan - crossSpan) / 2;
    for (const id of ids) {
      const n = nodes.get(id);
      if (isHoriz) {
        n.cx = cursor + primSize / 2;
        n.cy = crossCursor + n.h / 2;
        crossCursor += n.h + nodeGap;
      } else {
        n.cx = crossCursor + n.w / 2;
        n.cy = cursor + primSize / 2;
        crossCursor += n.w + nodeGap;
      }
    }
    cursor += primSize + rankGap;
  }

  const totalW = Math.ceil((isHoriz ? cursor - rankGap + pad : maxCrossSpan + pad * 2));
  const totalH = Math.ceil((isHoriz ? maxCrossSpan + pad * 2 : cursor - rankGap + pad));
  const markerId = `wf-arrow-${uid}`;

  const edgeSvg = edges.map((e) => {
    const a = nodes.get(e.from);
    const b = nodes.get(e.to);
    if (!a || !b) return '';
    const dash = e.style === 'dotted' ? ' stroke-dasharray="5 4"' : '';
    const sw = e.style === 'thick' ? '2.4' : '1.5';
    const marker = e.directed ? ` marker-end="url(#${markerId})"` : '';
    let d = '';
    let lx = 0;
    let ly = 0;

    if (e.from === e.to) {
      const sx = a.cx + a.w / 2;
      const sy = a.cy - 10;
      const ex = a.cx + a.w / 2;
      const ey = a.cy + 10;
      d = `M ${sx.toFixed(1)} ${sy.toFixed(1)} C ${(sx + 38).toFixed(1)} ${(sy - 26).toFixed(1)}, ${(ex + 38).toFixed(1)} ${(ey + 26).toFixed(1)}, ${ex.toFixed(1)} ${ey.toFixed(1)}`;
      lx = sx + 32;
      ly = a.cy;
    } else if (isHoriz) {
      const forward = (!isRev && b.cx >= a.cx) || (isRev && b.cx <= a.cx);
      const sx = a.cx + (forward !== isRev ? a.w / 2 : -a.w / 2);
      const ex = b.cx + (forward !== isRev ? -b.w / 2 : b.w / 2);
      if (Math.abs(b.cx - a.cx) < 10 || !forward) {
        const arc = Math.max(28, Math.abs(b.cy - a.cy) * 0.25);
        d = `M ${sx.toFixed(1)} ${a.cy.toFixed(1)} C ${(sx + (forward ? 20 : -arc)).toFixed(1)} ${(a.cy - 20).toFixed(1)}, ${(ex + (forward ? -20 : -arc)).toFixed(1)} ${(b.cy - 20).toFixed(1)}, ${ex.toFixed(1)} ${b.cy.toFixed(1)}`;
        lx = (sx + ex) / 2 - (forward ? 0 : arc * 0.6);
        ly = (a.cy + b.cy) / 2 - 12;
      } else {
        const midX = (sx + ex) / 2;
        d = `M ${sx.toFixed(1)} ${a.cy.toFixed(1)} C ${midX.toFixed(1)} ${a.cy.toFixed(1)}, ${midX.toFixed(1)} ${b.cy.toFixed(1)}, ${ex.toFixed(1)} ${b.cy.toFixed(1)}`;
        lx = midX;
        ly = (a.cy + b.cy) / 2;
      }
    } else {
      const forward = (!isRev && b.cy >= a.cy) || (isRev && b.cy <= a.cy);
      const sy = a.cy + (forward !== isRev ? a.h / 2 : -a.h / 2);
      const ey = b.cy + (forward !== isRev ? -b.h / 2 : b.h / 2);
      if (Math.abs(b.cy - a.cy) < 10 || !forward) {
        const arc = Math.max(36, Math.abs(b.cx - a.cx) * 0.35 + 24);
        d = `M ${(a.cx + a.w / 2).toFixed(1)} ${a.cy.toFixed(1)} C ${(a.cx + a.w / 2 + arc).toFixed(1)} ${a.cy.toFixed(1)}, ${(b.cx + b.w / 2 + arc).toFixed(1)} ${b.cy.toFixed(1)}, ${(b.cx + b.w / 2).toFixed(1)} ${b.cy.toFixed(1)}`;
        lx = Math.max(a.cx + a.w / 2, b.cx + b.w / 2) + arc * 0.7;
        ly = (a.cy + b.cy) / 2;
      } else {
        const midY = (sy + ey) / 2;
        d = `M ${a.cx.toFixed(1)} ${sy.toFixed(1)} C ${a.cx.toFixed(1)} ${midY.toFixed(1)}, ${b.cx.toFixed(1)} ${midY.toFixed(1)}, ${b.cx.toFixed(1)} ${ey.toFixed(1)}`;
        lx = (a.cx + b.cx) / 2;
        ly = midY;
      }
    }

    let lblSvg = '';
    if (e.label) {
      const bw = Math.max(28, e.label.length * 6.8 + 14);
      const bh = 19;
      lblSvg = `<rect x="${(lx - bw / 2).toFixed(1)}" y="${(ly - bh / 2).toFixed(1)}" width="${bw.toFixed(1)}" height="${bh}" rx="6" fill="var(--surface)" stroke="var(--border-strong)" stroke-width="1"/><text x="${lx.toFixed(1)}" y="${ly.toFixed(1)}" text-anchor="middle" dominant-baseline="central" font-size="11" font-weight="500" fill="var(--muted)">${esc(e.label)}</text>`;
    }
    return `<path d="${d}" fill="none" stroke="var(--iris)" stroke-opacity="0.82" stroke-width="${sw}"${dash}${marker}/>${lblSvg}`;
  }).join('');

  const nodeSvg = nodeOrder.map((id) => {
    const n = nodes.get(id);
    const x = n.cx - n.w / 2;
    const y = n.cy - n.h / 2;
    let shapeSvg = '';
    if (n.shape === 'diamond') {
      const pts = `${n.cx.toFixed(1)},${y.toFixed(1)} ${(x + n.w).toFixed(1)},${n.cy.toFixed(1)} ${n.cx.toFixed(1)},${(y + n.h).toFixed(1)} ${x.toFixed(1)},${n.cy.toFixed(1)}`;
      shapeSvg = `<polygon points="${pts}" fill="var(--brand-soft)" stroke="var(--iris)" stroke-width="1.4"/>`;
    } else if (n.shape === 'circle') {
      shapeSvg = `<circle cx="${n.cx.toFixed(1)}" cy="${n.cy.toFixed(1)}" r="${(n.w / 2).toFixed(1)}" fill="var(--surface-2)" stroke="var(--iris)" stroke-width="1.4"/>`;
    } else if (n.shape === 'stadium') {
      shapeSvg = `<rect x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${n.w.toFixed(1)}" height="${n.h.toFixed(1)}" rx="${(n.h / 2).toFixed(1)}" fill="var(--surface-2)" stroke="var(--border-strong)" stroke-width="1.4"/>`;
    } else if (n.shape === 'cylinder') {
      const ry = 7;
      shapeSvg = `<path d="M ${x.toFixed(1)} ${(y + ry).toFixed(1)} v ${(n.h - ry * 2).toFixed(1)} a ${(n.w / 2).toFixed(1)} ${ry} 0 0 0 ${n.w.toFixed(1)} 0 v -${(n.h - ry * 2).toFixed(1)} z" fill="var(--surface-2)" stroke="var(--border-strong)" stroke-width="1.4"/><ellipse cx="${n.cx.toFixed(1)}" cy="${(y + ry).toFixed(1)}" rx="${(n.w / 2).toFixed(1)}" ry="${ry}" fill="var(--raised)" stroke="var(--border-strong)" stroke-width="1.4"/>`;
    } else if (n.shape === 'sub') {
      shapeSvg = `<rect x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${n.w.toFixed(1)}" height="${n.h.toFixed(1)}" rx="6" fill="var(--surface-2)" stroke="var(--border-strong)" stroke-width="1.4"/><line x1="${(x + 8).toFixed(1)}" y1="${y.toFixed(1)}" x2="${(x + 8).toFixed(1)}" y2="${(y + n.h).toFixed(1)}" stroke="var(--border-strong)" stroke-width="1.1"/><line x1="${(x + n.w - 8).toFixed(1)}" y1="${y.toFixed(1)}" x2="${(x + n.w - 8).toFixed(1)}" y2="${(y + n.h).toFixed(1)}" stroke="var(--border-strong)" stroke-width="1.1"/>`;
    } else if (n.shape === 'flag') {
      const pts = `${x.toFixed(1)},${y.toFixed(1)} ${(x + n.w).toFixed(1)},${y.toFixed(1)} ${(x + n.w).toFixed(1)},${(y + n.h).toFixed(1)} ${x.toFixed(1)},${(y + n.h).toFixed(1)} ${(x + 11).toFixed(1)},${n.cy.toFixed(1)}`;
      shapeSvg = `<polygon points="${pts}" fill="var(--surface-2)" stroke="var(--border-strong)" stroke-width="1.4"/>`;
    } else {
      const rx = n.shape === 'round' ? '12' : '8';
      shapeSvg = `<rect x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${n.w.toFixed(1)}" height="${n.h.toFixed(1)}" rx="${rx}" fill="var(--surface-2)" stroke="var(--border-strong)" stroke-width="1.4"/>`;
    }
    return `<g>${shapeSvg}${renderSvgTextLines(n.lines, n.cx, n.cy, { fontSize: 12, lineHeight: 16, fill: 'var(--text)', weight: 500 })}</g>`;
  }).join('');

  return {
    ok: true,
    svg: `<svg class="artifact-mermaid-svg" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${totalW} ${totalH}" width="${totalW}" height="${totalH}" role="img" aria-label="Mermaid flowchart diagram">
      <defs>
        <marker id="${markerId}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">
          <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="var(--iris)"/>
        </marker>
      </defs>
      ${edgeSvg}
      ${nodeSvg}
    </svg>`,
  };
}

function renderSequenceDiagramSvg(lines, uid) {
  const participants = new Map();
  const order = [];
  const events = [];

  const ensurePart = (rawId, rawLabel = '') => {
    const id = String(rawId || '').trim();
    if (!id) return null;
    if (!participants.has(id)) {
      participants.set(id, { id, label: rawLabel ? rawLabel.trim() : id });
      order.push(id);
    } else if (rawLabel && rawLabel.trim()) {
      participants.get(id).label = rawLabel.trim();
    }
    return id;
  };

  for (const rawLine of lines.slice(1)) {
    const ln = rawLine.trim().replace(/;+$/, '');
    if (!ln || ln.startsWith('%%')) continue;
    let m;
    if ((m = ln.match(/^(?:participant|actor)\s+([A-Za-z0-9_.-]+)(?:\s+as\s+(.+))?$/i))) {
      ensurePart(m[1], m[2] || m[1]);
      continue;
    }
    if ((m = ln.match(/^Note\s+(?:over\s+([A-Za-z0-9_.-]+)(?:\s*,\s*([A-Za-z0-9_.-]+))?|(left|right)\s+of\s+([A-Za-z0-9_.-]+))\s*:\s*(.*)$/i))) {
      if (m[1]) {
        const a = ensurePart(m[1]);
        const b = ensurePart(m[2] || m[1]);
        events.push({ kind: 'note', from: a, to: b, text: m[5].trim() });
      } else {
        const p = ensurePart(m[4]);
        events.push({ kind: 'note', from: p, to: p, side: m[3].toLowerCase(), text: m[5].trim() });
      }
      continue;
    }
    if ((m = ln.match(/^([A-Za-z0-9_.-]+)\s*(-->>|->>|-->|->|--x|-x|--\)|-\))\s*([A-Za-z0-9_.-]+)\s*:\s*(.*)$/))) {
      const from = ensurePart(m[1]);
      const to = ensurePart(m[3]);
      const op = m[2];
      events.push({
        kind: 'msg',
        from,
        to,
        dashed: op.startsWith('--'),
        isCross: op.endsWith('x'),
        label: m[4].trim(),
      });
    }
  }

  if (!order.length) return { ok: false, reason: 'No sequence participants or messages found.' };

  const padX = 36;
  const colGap = 44;
  const colW = Math.max(118, ...order.map((id) => Math.min(200, participants.get(id).label.length * 7.6 + 32)));
  const boxH = 38;
  const topY = 26;
  const rowGap = 48;
  const posX = new Map();
  order.forEach((id, idx) => {
    posX.set(id, padX + colW / 2 + idx * (colW + colGap));
  });

  const bodyStartY = topY + boxH + 34;
  const noteLineHeight = 14;
  const eventLayouts = events.map((ev) => {
    if (ev.kind === 'note') {
      const noteLines = wrapSvgTextLines(ev.text, 28);
      const maxLen = Math.max(...noteLines.map((ln) => ln.length), 1);
      const nw = Math.max(96, Math.min(220, maxLen * 6.5 + 22));
      const nh = Math.max(28, noteLines.length * noteLineHeight + 14);
      return { noteLines, nw, nh, rowH: Math.max(rowGap, nh + 18) };
    }
    return { rowH: rowGap };
  });
  let yCursor = bodyStartY + 8;
  const eventYs = eventLayouts.map((lay) => {
    const cy = yCursor + (lay.nh ? (lay.nh - 28) / 2 : 0);
    yCursor += lay.rowH;
    return cy;
  });
  const bodyHeight = Math.max(60, yCursor - bodyStartY + 10);
  const footY = bodyStartY + bodyHeight;
  const totalW = Math.ceil(padX * 2 + order.length * colW + Math.max(0, order.length - 1) * colGap);
  const totalH = Math.ceil(footY + boxH + 26);
  const markerId = `ws-arrow-${uid}`;

  const lifelinesSvg = order.map((id) => {
    const x = posX.get(id);
    const label = participants.get(id).label;
    return `<line x1="${x.toFixed(1)}" y1="${(topY + boxH).toFixed(1)}" x2="${x.toFixed(1)}" y2="${footY.toFixed(1)}" stroke="var(--border-strong)" stroke-width="1.3" stroke-dasharray="4 4"/>
      <rect x="${(x - colW / 2).toFixed(1)}" y="${topY}" width="${colW}" height="${boxH}" rx="8" fill="var(--surface-2)" stroke="var(--border-strong)" stroke-width="1.4"/>
      ${renderSvgTextLines(splitMermaidLabel(label), x, topY + boxH / 2, { fontSize: 12, lineHeight: 15, fill: 'var(--text)', weight: 600 })}
      <rect x="${(x - colW / 2).toFixed(1)}" y="${footY}" width="${colW}" height="${boxH}" rx="8" fill="var(--surface-2)" stroke="var(--border-strong)" stroke-width="1.4"/>
      ${renderSvgTextLines(splitMermaidLabel(label), x, footY + boxH / 2, { fontSize: 12, lineHeight: 15, fill: 'var(--text)', weight: 600 })}`;
  }).join('');

  const eventsSvg = events.map((ev, idx) => {
    const y = eventYs[idx];
    if (ev.kind === 'note') {
      const { noteLines, nw, nh } = eventLayouts[idx];
      const x1 = posX.get(ev.from);
      const x2 = posX.get(ev.to);
      const cx = (x1 + x2) / 2 + (ev.side === 'right' ? 54 : ev.side === 'left' ? -54 : 0);
      return `<rect x="${(cx - nw / 2).toFixed(1)}" y="${(y - nh / 2).toFixed(1)}" width="${nw.toFixed(1)}" height="${nh}" rx="6" fill="var(--brand-soft)" stroke="var(--iris)" stroke-width="1.1"/>
        ${renderSvgTextLines(noteLines, cx, y, { fontSize: 11, lineHeight: noteLineHeight, fill: 'var(--text)', weight: 500 })}`;
    }
    const sx = posX.get(ev.from);
    const ex = posX.get(ev.to);
    const dash = ev.dashed ? ' stroke-dasharray="5 4"' : '';
    if (ev.from === ev.to) {
      const loopW = 36;
      const d = `M ${sx.toFixed(1)} ${(y - 8).toFixed(1)} H ${(sx + loopW).toFixed(1)} V ${(y + 12).toFixed(1)} H ${sx.toFixed(1)}`;
      const lx = sx + loopW + 8;
      return `<path d="${d}" fill="none" stroke="var(--iris)" stroke-width="1.5"${dash} marker-end="url(#${markerId})"/>
        ${ev.label ? `<text x="${lx.toFixed(1)}" y="${(y + 2).toFixed(1)}" text-anchor="start" dominant-baseline="central" font-size="11" fill="var(--text)">${esc(ev.label)}</text>` : ''}`;
    }
    const midX = (sx + ex) / 2;
    const headSvg = ev.isCross
      ? `<path d="M ${(ex - 5).toFixed(1)} ${(y - 5).toFixed(1)} L ${(ex + 5).toFixed(1)} ${(y + 5).toFixed(1)} M ${(ex + 5).toFixed(1)} ${(y - 5).toFixed(1)} L ${(ex - 5).toFixed(1)} ${(y + 5).toFixed(1)}" stroke="var(--danger)" stroke-width="1.6"/>`
      : '';
    const lineEndAttr = ev.isCross ? '' : ` marker-end="url(#${markerId})"`;
    const bw = ev.label ? Math.max(36, ev.label.length * 6.5 + 14) : 0;
    return `<line x1="${sx.toFixed(1)}" y1="${y.toFixed(1)}" x2="${ex.toFixed(1)}" y2="${y.toFixed(1)}" stroke="var(--iris)" stroke-width="1.5"${dash}${lineEndAttr}/>${headSvg}
      ${ev.label ? `<rect x="${(midX - bw / 2).toFixed(1)}" y="${(y - 21).toFixed(1)}" width="${bw.toFixed(1)}" height="18" rx="5" fill="var(--surface)" stroke="var(--border)" stroke-width="1"/><text x="${midX.toFixed(1)}" y="${(y - 12).toFixed(1)}" text-anchor="middle" dominant-baseline="central" font-size="11" font-weight="500" fill="var(--text)">${esc(ev.label)}</text>` : ''}`;
  }).join('');

  return {
    ok: true,
    svg: `<svg class="artifact-mermaid-svg" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${totalW} ${totalH}" width="${totalW}" height="${totalH}" role="img" aria-label="Mermaid sequence diagram">
      <defs>
        <marker id="${markerId}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto-start-reverse">
          <path d="M 0 1.5 L 10 5 L 0 8.5 z" fill="var(--iris)"/>
        </marker>
      </defs>
      ${lifelinesSvg}
      ${eventsSvg}
    </svg>`,
  };
}

function renderMermaidOffline(source, uniqueKey = 'm0') {
  const lines = String(source || '').replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');
  const firstIdx = lines.findIndex((l) => {
    const t = l.trim();
    return t.length > 0 && !t.startsWith('%%');
  });
  const firstMeaningful = firstIdx >= 0 ? lines[firstIdx].trim() : '';
  const uid = sanitizeSvgToken(uniqueKey, 'm0');

  const flowMatch = firstMeaningful.match(/^(?:flowchart|graph)(?:\s+(TD|TB|LR|RL|BT))?/i);
  if (flowMatch) {
    return renderFlowchartSvg(lines.slice(firstIdx), (flowMatch[1] || 'TD').toUpperCase(), uid);
  }
  if (/^sequenceDiagram\b/i.test(firstMeaningful)) {
    return renderSequenceDiagramSvg(lines.slice(firstIdx), uid);
  }
  return {
    ok: false,
    reason: `Offline preview supports flowchart/graph and sequenceDiagram (got "${firstMeaningful.split(/\s+/)[0] || 'unknown'}").`,
  };
}

function renderArtifactsTab(s, browserState = {}) {
  let rustList = [];
  try {
    rustList = JSON.parse(s.chatArtifactsJson || '[]');
    if (!Array.isArray(rustList)) rustList = [];
  } catch { rustList = []; }
  const inlineList = Array.isArray(browserState.inlineArtifacts)
    ? browserState.inlineArtifacts.map((a) => ({ ...a, isInline: true }))
    : [];
  const rustIds = new Set(rustList.map((a) => a.id));
  const list = [...rustList, ...inlineList.filter((a) => a && a.id && !rustIds.has(a.id))];

  if (!list.length) {
    return `<div class="explorer-empty" style="padding:28px 18px;text-align:center">
      <div style="font-weight:600;color:var(--text);margin-bottom:6px">No artifacts yet</div>
      <div style="color:var(--muted);font-size:12.5px">Ask Chat mode to build an interactive calculator, chart, SVG, Mermaid diagram, table, or formatted brief. Snapshots appear here without touching your disk.</div>
    </div>`;
  }
  const preferredId = browserState.selectedInlineId || s.activeArtifactId || list[list.length - 1].id;
  const active = list.find((a) => a.id === preferredId) || list[list.length - 1];
  const viewMode = browserState.artifactViewMode === 'code' ? 'code' : 'preview';
  const kind = String(active.kind || 'markdown').toLowerCase();
  const content = String(active.content || '');
  let stageHtml = '';
  if (viewMode === 'code') {
    stageHtml = `<pre class="md-pre" style="margin:0;border-radius:0;min-height:100%;padding:14px"><code>${esc(content)}</code></pre>`;
  } else if (kind === 'html') {
    const cspHtml = injectSandboxCsp(content, { allowScripts: true });
    stageHtml = `<iframe class="artifact-sandbox-frame" sandbox="allow-scripts" referrerpolicy="no-referrer" srcdoc="${esc(cspHtml)}"></iframe>`;
  } else if (kind === 'svg') {
    const wrapped = injectSandboxCsp(
      `<!doctype html><html><head><meta charset="utf-8"></head><body style="margin:0;display:flex;align-items:center;justify-content:center;min-height:100vh;background:#ffffff">${content}</body></html>`,
      { allowScripts: false }
    );
    stageHtml = `<iframe class="artifact-sandbox-frame" sandbox="" referrerpolicy="no-referrer" srcdoc="${esc(wrapped)}"></iframe>`;
  } else if (kind === 'mermaid') {
    const res = renderMermaidOffline(content, active.id);
    if (res.ok) {
      stageHtml = `<div class="artifact-mermaid-wrap">${res.svg}</div>`;
    } else {
      stageHtml = `<div class="artifact-mermaid-fallback">
        <div class="artifact-mermaid-banner">
          <span>${esc(res.reason)}</span>
          <button type="button" class="btn artifact-inline-btn" data-action="toggle-artifact-view" data-val="code">Code</button>
        </div>
        <pre class="md-pre" style="margin:0;border-radius:0;padding:14px"><code>${esc(content)}</code></pre>
      </div>`;
    }
  } else if (kind === 'csv') {
    stageHtml = renderCsvTableHtml(content);
  } else if (kind === 'json') {
    let pretty = content;
    try { pretty = JSON.stringify(JSON.parse(content), null, 2); } catch {}
    stageHtml = `<pre class="md-pre" style="margin:0;border-radius:0;min-height:100%;padding:14px"><code>${esc(pretty)}</code></pre>`;
  } else {
    stageHtml = `<div class="prose artifact-md-body">${renderMarkdownDocument(content)}</div>`;
  }
  const sourceNote = active.isInline ? 'inline preview (not on disk)' : 'snapshot (not on disk)';
  return `<div class="artifact-viewer">
    ${list.length > 1 ? `<div class="artifact-viewer-tabs">${list.map((a) => `<button type="button" class="explorer-head-pill${a.id === active.id ? ' is-active' : ''}" data-action="${a.isInline ? 'select-inline-artifact' : 'open-artifact'}" data-id="${esc(a.id)}">${esc(a.title || 'Artifact')}</button>`).join('')}</div>` : ''}
    <div class="artifact-viewer-bar">
      <div style="min-width:0">
        <div style="font-size:12.5px;font-weight:600;color:var(--text);overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(active.title || 'Artifact')}</div>
        <div style="font-size:11px;color:var(--muted)">${esc(kind.toUpperCase())} · ${esc(sourceNote)}</div>
      </div>
      <div style="display:inline-flex;align-items:center;gap:4px;flex-shrink:0">
        <button type="button" class="explorer-head-pill${viewMode === 'preview' ? ' is-active' : ''}" data-action="toggle-artifact-view" data-val="preview">Preview</button>
        <button type="button" class="explorer-head-pill${viewMode === 'code' ? ' is-active' : ''}" data-action="toggle-artifact-view" data-val="code">Code</button>
        <button type="button" class="icon-button quiet" data-action="copy-text" data-text="${esc(content)}" title="Copy content">${icon('copy')}</button>
        ${active.isInline ? '' : `<button type="button" class="icon-button quiet" data-action="download-artifact" data-id="${esc(active.id)}" title="Download snapshot">${icon('download')}</button>`}
      </div>
    </div>
    <div class="artifact-viewer-stage">${stageHtml}</div>
  </div>`;
}

export function renderExplorerBody(s, recentToggleKey = '', browserState = {}) {
  if (!s.auxOpen) return '';
  // Chat mode has no file tree, terminal output, diff view, or repo skills panel.
  if ((s.codeChatMode ?? 0) === 1 && [1, 2, 3, 5].includes(s.rightTab)) return '';
  switch (s.rightTab) {
    case 0: return renderLocalBrowser(s, browserState);
    case 1: return renderFiles(s);
    case 2: return renderTerminal(s);
    case 3: return renderChanges(s, recentToggleKey);
    case 4: return renderUsageTab(s);
    case 5: return renderSkillsTab(s);
    case 7: return renderArtifactsTab(s, browserState);
    default: return renderNewTab();
  }
}
