import { icon } from './icons.js';
import { esc, isSafeExternalUrl } from './markdown.js';

const ALLOWED_UPDATE_STATUSES = ['idle', 'checking', 'up_to_date', 'unavailable', 'available', 'downloading', 'verifying', 'ready', 'installing', 'error'];

const SETTINGS_CATEGORIES = [
  { id: 0, label: 'General', icon: 'settings', subtitle: 'Workspace folder, tool approval rules, and compaction thresholds.', keys: 'general workspace approval policy threshold auto compact density contrast' },
  { id: 1, label: 'Notifications', icon: 'bell', subtitle: 'Turn completion alerts, desktop notifications, and event log.', keys: 'notifications bell badge alert history warnings' },
  { id: 2, label: 'Account', icon: 'user', subtitle: 'Local identity, git author, and session telemetry.', keys: 'account git author user identity streak' },
  { id: 3, label: 'Appearance', icon: 'palette', subtitle: 'Theme mode, surface density, and border contrast.', keys: 'appearance theme dark light porcelain palette density contrast' },
  { id: 4, label: 'Usage', icon: 'barChart', subtitle: 'Daily hours, streak calendar, and context limits.', keys: 'usage quota limits tokens cost streak daily hours context' },
  { id: 5, label: 'Billing', icon: 'creditCard', subtitle: 'Built-in free quota tiers, BYOK API keys, and OAuth plans.', keys: 'billing plan pricing free pro byok subscription' },
  { id: 6, label: 'Model Providers', icon: 'key', subtitle: 'Connected model providers, OAuth login CLI, and API keys.', keys: 'providers api keys openai anthropic google oauth login' },
  { id: 7, label: 'Developer API', icon: 'server', subtitle: 'Manage Model Context Protocol (MCP) servers and engine worker.', keys: 'developer api mcp servers stdio remote transport restart engine' },
  { id: 8, label: 'Project settings', icon: 'folderOpen', subtitle: 'Branch creation, git worktrees, and WIGGLE.md instructions.', keys: 'project git branch worktree wiggle.md agents.md instructions repository' },
  { id: 9, label: 'Skills', icon: 'bookOpen', subtitle: 'Create and insert workspace agent skills (SKILL.md).', keys: 'skills skill.md instructions slash prompts' },
  { id: 10, label: 'Keyboard shortcuts', icon: 'command', subtitle: 'Shell hotkeys, paste image, and ! terminal shortcuts.', keys: 'keyboard shortcuts hotkeys ctrl paste' },
  { id: 11, label: 'Apps & downloads', icon: 'laptop', subtitle: 'Tervixa Wiggle version, engine binary path, folders, and stderr log.', keys: 'apps downloads version binary path config logs stderr' },
  { id: 12, label: 'Archived', icon: 'archive', subtitle: 'Restore or permanently remove archived sessions.', keys: 'archived sessions restore delete trash' },
];

function renderSettingsBody(s, sec) {
  const isKiloActive = String(s.activeProvider || '').toLowerCase() === 'kilo' || /kilo/i.test(s.engineInfo || '');
  const activeProviderLabel = isKiloActive ? 'Kilo AI Gateway (Hourly Free)' : (s.activeProvider || 'Built-in');
  const permMode = s.approvalMode === 'turbo' ? 'turbo' : (s.approvalMode === 'auto' ? 'auto' : 'suggest');
  const switchRow = (title, desc, checked, action) => `<div class="settings-card-row settings-card-split">
    <div class="settings-card-copy">
      <div class="settings-section-title">${esc(title)}</div>
      <div class="settings-section-description">${esc(desc)}</div>
    </div>
    <button type="button" class="mcp-switch" role="switch" aria-checked="${checked ? 'true' : 'false'}" data-action="${action}">
      <span class="mcp-switch-thumb"></span>
    </button>
  </div>`;

  if (sec === 0) {
    return `<div class="settings-card">
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Active workspace</div>
          <div class="settings-section-description">${esc(s.workspaceFull || s.workspace)}</div>
        </div>
        <div style="display:flex;gap:8px;flex-shrink:0">
          <button type="button" class="btn" style="margin:0" data-action="open-in-explorer" data-path="${esc(s.workspaceFull)}">Open Explorer</button>
          <button type="button" class="btn primary" style="margin:0" data-action="pick-project">Switch Folder...</button>
        </div>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Tool & Command Approval Policy</div>
          <div class="settings-section-description">Request Review asks before sensitive operations; Auto decides on safe commands; Turbo runs without prompts.</div>
        </div>
        <div style="display:flex;gap:6px;flex-wrap:wrap;flex-shrink:0">
          <button type="button" class="btn${permMode === 'suggest' ? ' primary' : ''}" style="margin:0" data-action="set-approval" data-mode="suggest" title="Ask before sensitive operations">Request Review</button>
          <button type="button" class="btn${permMode === 'auto' ? ' primary' : ''}" style="margin:0" data-action="set-approval" data-mode="auto" title="Automatically decide if commands run">Auto</button>
          <button type="button" class="btn${permMode === 'turbo' ? ' primary' : ''}" style="margin:0" data-action="set-approval" data-mode="turbo" title="Run all commands without restrictions">Turbo</button>
        </div>
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('slidersHorizontal')} <span>Behavior & Display</span></h3>
    <div class="settings-card">
      ${switchRow('Auto-compact context', 'Automatically summarize long sessions at ' + (s.autoCompactThreshold || 80) + '% usage.', s.autoCompact, 'toggle-auto-compact')}
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Auto-compact threshold</div>
          <div class="settings-section-description">Context window percentage that triggers automatic summarization.</div>
        </div>
        <div class="settings-threshold-pills">
          ${[60, 70, 80, 90].map((pct) => `<button type="button" class="btn${(s.autoCompactThreshold || 80) === pct ? ' primary' : ''}" style="margin:0;min-height:28px;padding:0 10px" data-action="set-auto-compact-threshold" data-val="${pct}">${pct}%</button>`).join('')}
        </div>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Persistent Mode horizon</div>
          <div class="settings-section-description">Maximum autonomous runtime per Persistent run before automatic handoff.</div>
        </div>
        <div class="settings-threshold-pills">
          ${[[12, '12h'], [24, '24h'], [48, '48h'], [72, '72h'], [0, 'Unlimited']].map(([hrs, lbl]) => `<button type="button" class="btn${(s.persistentMaxHours ?? 48) === hrs ? ' primary' : ''}" style="margin:0;min-height:28px;padding:0 10px" data-action="set-persistent-max-hours" data-val="${hrs}">${lbl}</button>`).join('')}
        </div>
      </div>
      ${switchRow('Keep PC awake in Persistent Mode', 'Prevent system sleep while 48h+ autonomous invention cycles are running.', s.persistentKeepAwake !== false, 'toggle-persistent-keep-awake')}
      ${switchRow('Show startup splash screen', 'Play the opening animation when launching wigglecode.', s.showSplashScreen !== false, 'toggle-show-splash-screen')}
      ${switchRow('Compact density', 'Tighten sidebar and tree row heights for high information density.', s.isCompact, 'toggle-compact-density')}
      ${switchRow('Strong border contrast', 'Crisper panel dividers and edge contrast.', s.isHighContrast, 'toggle-high-contrast')}
    </div>
    ${s.settingsFeedback ? `<div class="settings-status">${esc(s.settingsFeedback)}</div>` : ''}`;
  }

  if (sec === 1) {
    const notifs = s.notifications || [];
    return `<div class="settings-card" style="margin-bottom:16px">
      ${switchRow('Turn completion badge', 'Log completed turns in the Bell feed and show unread count badge.', Boolean(s.turnCompletionBadge), 'toggle-turn-completion-badge')}
      ${switchRow('Desktop failure & approval alerts', 'Highlight errors and interactive approval prompts prominently.', Boolean(s.desktopNotifications), 'toggle-desktop-notifications')}
    </div>
    <h3 class="settings-card-heading">${icon('bell')} <span>Notification History (${notifs.length})</span></h3>
    <div class="settings-card">
      <div class="settings-card-row settings-card-split">
        <span style="font-size:var(--font-size-ui);color:var(--muted)">Unread: ${s.unreadCount || 0}</span>
        <div style="display:flex;gap:8px">
          <button type="button" class="btn" style="margin:0" data-action="mark-notifications-read">Mark all read</button>
          <button type="button" class="btn" style="margin:0" data-action="clear-notifications">Clear history</button>
        </div>
      </div>
      ${notifs.map((n) => `<div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">${n.unread ? '● ' : ''}${esc(n.title)} <span style="font-weight:400;color:var(--faint);font-size:var(--font-size-caption)">${esc(n.time)}</span></div>
          <div class="settings-section-description">${esc(n.detail)}</div>
        </div>
        <span class="tab-badge" style="color:${n.kind === 'error' ? 'var(--danger-text)' : n.kind === 'warning' ? 'var(--warning-text)' : 'var(--ok,#4ade80)'}">${esc(n.kind)}</span>
      </div>`).join('') || '<div class="settings-card-row explorer-empty">No notifications logged yet in this session.</div>'}
    </div>
    ${s.settingsFeedback ? `<div class="settings-status">${esc(s.settingsFeedback)}</div>` : ''}`;
  }

  if (sec === 2) {
    return `<div class="settings-card">
      <div class="settings-card-row settings-card-split">
        <div class="settings-section-title">Git Author Identity</div>
        <strong style="font-size:var(--font-size-ui);color:var(--text)">${esc(s.gitAuthor || 'Local Git user')}</strong>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-section-title">Environment</div>
        <strong style="font-size:var(--font-size-ui)">${isKiloActive ? 'Fast Chat (Kilo AI Gateway) + ACP' : 'Local Wiggle Engine (ACP)'}</strong>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-section-title">Engine Status</div>
        <strong style="font-size:var(--font-size-ui);color:var(--muted)">${esc(s.engineInfo)}</strong>
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('flame')} <span>Activity & Streak</span></h3>
    <div class="settings-card">
      <div class="settings-card-row">
        <div class="account-streak-line">
          <span class="account-streak-label">${icon('flame')} ${s.streakDays || 0}-day coding streak</span>
          <span class="account-streak-dots">${(s.weekDays || []).map((d) => (d.active ? '●' : '○')).join(' ')}</span>
        </div>
        <div style="font-size:var(--font-size-label);color:var(--muted);margin-top:4px">${s.totalSessionsDb || 0} sessions recorded · Active today: ${esc(s.dailyHoursLabel)}.</div>
      </div>
    </div>`;
  }

  if (sec === 3) {
    return `<div class="settings-card" style="padding:16px">
      <div class="settings-section-title" style="margin-bottom:4px">Workspace Theme</div>
      <div class="settings-section-description" style="margin-bottom:14px">Choose a color atmosphere for your desktop workbench.</div>
      <div class="theme-preview-grid">
        <button type="button" class="theme-preview-card${!s.isLight ? ' is-selected' : ''}" data-action="select-palette" data-val="wiggle">
          <div class="theme-mini-win is-dark">
            <div class="theme-mini-sb"><span></span><span></span><span></span></div>
            <div class="theme-mini-main">
              <div class="theme-mini-msg-u"></div>
              <div class="theme-mini-msg-a"></div>
              <div class="theme-mini-comp"></div>
            </div>
          </div>
          <div class="theme-preview-meta">
            <span>${icon('moon')} Obsidian Dark</span>
            ${!s.isLight ? `<span class="tab-badge">Active</span>` : ''}
          </div>
        </button>
        <button type="button" class="theme-preview-card${s.isLight ? ' is-selected' : ''}" data-action="select-palette" data-val="wiggle-light">
          <div class="theme-mini-win is-light">
            <div class="theme-mini-sb"><span></span><span></span><span></span></div>
            <div class="theme-mini-main">
              <div class="theme-mini-msg-u"></div>
              <div class="theme-mini-msg-a"></div>
              <div class="theme-mini-comp"></div>
            </div>
          </div>
          <div class="theme-preview-meta">
            <span>${icon('sun')} Porcelain Light</span>
            ${s.isLight ? `<span class="tab-badge">Active</span>` : ''}
          </div>
        </button>
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('slidersHorizontal')} <span>Surface Density & Contrast</span></h3>
    <div class="settings-card">
      ${switchRow('Compact density', 'Tighten sidebar and tree row height for maximum density.', s.isCompact, 'toggle-compact-density')}
      ${switchRow('Strong border contrast', 'Sharpen hairline dividers and card edges.', s.isHighContrast, 'toggle-high-contrast')}
    </div>`;
  }

  if (sec === 4) {
    return `<div class="kpi-grid" style="margin-bottom:16px">
      <div class="kpi-tile">
        <span class="kpi-label">Active Today</span>
        <span class="kpi-val">${esc(s.dailyHoursLabel || '0m')}</span>
      </div>
      <div class="kpi-tile">
        <span class="kpi-label">Coding Streak</span>
        <span class="kpi-val">${s.streakDays || 0} days</span>
      </div>
      <div class="kpi-tile">
        <span class="kpi-label">Free Quota Left</span>
        <span class="kpi-val">${s.usageRemaining >= 0 ? s.usageRemaining + '%' : 'Unlimited'}</span>
      </div>
    </div>
    <div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Daily Hours (${esc(s.dailyHoursLabel)})</div>
          <div class="settings-section-description">Active focus timer across workspaces (${esc(s.sessionTimerLabel)}).</div>
        </div>
        <button type="button" class="btn" style="margin:0" data-action="toggle-session-pause">${s.sessionPaused ? 'Resume Timer' : 'Pause Timer'}</button>
      </div>
      <div class="settings-card-row">
        <div style="display:flex;justify-content:space-between;font-size:var(--font-size-ui);margin-bottom:6px">
          <span>Daily Free Quota</span>
          <strong style="font-variant-numeric:tabular-nums">${s.usageRemaining >= 0 ? s.usageRemaining + '%' : 'Unlimited'} (${s.usageUsed || 0} / ${s.usageLimit || 200})</strong>
        </div>
        <div class="quota-progress"><span style="width:${s.usageRemaining >= 0 ? s.usageRemaining : 100}%"></span></div>
        <div style="font-size:var(--font-size-label);color:var(--muted);margin-top:6px">${esc(s.usageTip)} · Finished runs: ${s.finishedRuns || 0}</div>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Kilo AI Gateway Free Tier</div>
          <div class="settings-section-description">Anonymous Fast Chat models include up to 200 req/hr per IP with automatic hourly reset.</div>
        </div>
        <span class="tab-badge" style="color:${isKiloActive ? 'var(--ok,#4ade80)' : 'var(--muted)'}">200 req/hr · Hourly reset</span>
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('barChart')} <span>Weekly Activity & Active Context</span></h3>
    <div class="settings-card">
      <div class="settings-card-row">
        <div style="display:grid;grid-template-columns:repeat(7,1fr);gap:6px;margin-bottom:12px">
          ${(s.weekDays || []).map((d) => `<div style="text-align:center;padding:8px 4px;border-radius:var(--r-sm);background:${d.active ? 'color-mix(in srgb, var(--warn) 18%, transparent)' : 'var(--bg)'};color:${d.active ? 'var(--warning-text)' : 'var(--faint)'};border:1px solid var(--border)">
            <div style="font-size:var(--font-size-caption);font-weight:600">${esc(d.label)}</div>
            <div style="font-size:var(--font-size-ui);font-variant-numeric:tabular-nums;margin-top:2px">${d.count}</div>
          </div>`).join('')}
        </div>
        <div style="font-size:var(--font-size-ui);color:var(--muted)">Context: ${esc(s.contextSummary)} ${s.tokensLabel ? '· ' + esc(s.tokensLabel) : ''}</div>
      </div>
    </div>`;
  }

  if (sec === 5) {
    const storedCount = (s.providers || []).filter((p) => p.stored).length;
    return `<div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Built-in Free Tier & BYOK Architecture</div>
          <div class="settings-section-description">Zero Tervixa Wiggle subscription fee — use built-in free Beam models or bring your own API keys.</div>
        </div>
        <span class="tab-badge" style="color:var(--ok,#4ade80)">Free Plan · \$0/mo</span>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Included Free Allowance</div>
          <div class="settings-section-description">Built-in Engine: ${s.usageUsed || 0} of ${s.usageLimit || 200} daily requests (${esc(s.usageTip)}) · Kilo AI Gateway: 200 req/hr per IP (resets hourly).</div>
        </div>
        <strong>${isKiloActive ? '200 req/hr' : (s.usageRemaining >= 0 ? s.usageRemaining + '% left' : 'Unlimited')}</strong>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Connected BYOK / OAuth Providers</div>
          <div class="settings-section-description">${storedCount} saved credential(s) · Active: ${esc(activeProviderLabel)} ${s.usageCostLabel ? '· Last turn: ' + esc(s.usageCostLabel) : ''}</div>
        </div>
        <button type="button" class="btn primary" style="margin:0" data-action="select-settings-section" data-sec="6">Configure Keys</button>
      </div>
    </div>`;
  }

  if (sec === 6) {
    return `<div style="display:flex;gap:8px;margin-bottom:16px">
      <button type="button" class="btn" style="margin:0" data-action="launch-auth-login">OAuth Login CLI</button>
      <button type="button" class="btn" style="margin:0" data-action="refresh-providers">Refresh</button>
    </div>
    <div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row">
        <div class="settings-section-title" style="margin-bottom:8px">Add or Update API Key</div>
        <div style="display:flex;gap:8px;flex-wrap:wrap">
          <input id="api-provider-input" class="control-input" value="${esc(s.apiProviderId)}" placeholder="openai / anthropic / google" style="width:180px;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <input id="api-key-input" type="password" class="control-input" value="${esc(s.apiKeyValue)}" placeholder="Paste provider API key (sk-...)" style="flex:1;min-width:220px;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <button type="button" class="btn primary" style="margin:0" data-action="save-api-key">Save Key</button>
        </div>
        ${s.settingsFeedback ? `<div class="byok-feedback">${esc(s.settingsFeedback)}</div>` : ''}
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('key')} <span>Connected Providers</span></h3>
    <div class="settings-card">
      <div class="settings-card-row settings-card-split">
        <div>
          <strong>Kilo AI Gateway</strong>
          <span style="margin-left:8px;color:var(--muted);font-size:var(--font-size-ui)">Anonymous Fast Chat · 200 req/hr · resets hourly</span>
        </div>
        <span class="byok-badge" style="color:${isKiloActive ? 'var(--ok)' : 'var(--muted)'}">${isKiloActive ? 'Active (Hourly Free)' : 'Built-in Free'}</span>
      </div>
      ${(s.providers || []).map((p) => `<div class="settings-card-row settings-card-split">
        <div>
          <strong>${esc(p.name)}</strong>
          <span style="margin-left:8px;color:var(--muted);font-size:var(--font-size-ui)">${esc(p.account)}</span>
        </div>
        <span class="byok-badge" style="color:${p.stored ? 'var(--ok)' : 'var(--muted)'}">${esc(p.status)}</span>
      </div>`).join('') || '<div class="settings-card-row byok-empty" style="border:0;background:transparent"><strong>No saved keys</strong><p>Connect OpenAI, Anthropic, or Google keys via Provider Auth above.</p></div>'}
    </div>`;
  }

  if (sec === 7) {
    return `<div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Background Engine Worker</div>
          <div class="settings-section-description">${esc(s.engineInfo)} · Restart required after adding or toggling MCP servers.</div>
        </div>
        <button type="button" class="btn" style="margin:0" data-action="restart-engine">Restart Engine</button>
      </div>
    </div>
    <div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row">
        <div class="mcp-servers-actions" style="margin:0">
          <input id="mcp-name-input" class="control-input" value="${esc(s.newMcpName)}" placeholder="Server name" style="width:150px;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <select id="mcp-transport-select" class="control-input" style="width:110px;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 8px">
            <option value="remote" ${s.newMcpTransport !== 'local' ? 'selected' : ''}>remote</option>
            <option value="local" ${s.newMcpTransport === 'local' ? 'selected' : ''}>local</option>
          </select>
          <input id="mcp-url-input" class="control-input" value="${esc(s.newMcpUrl)}" placeholder="https://mcp.example.com/sse or npx command" style="flex:1;min-width:200px;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <button type="button" class="btn primary" style="margin:0" data-action="add-mcp-server">Add MCP</button>
          <button type="button" class="btn" style="margin:0" data-action="refresh-mcp">Refresh</button>
        </div>
        ${s.settingsFeedback ? `<div class="settings-status">${esc(s.settingsFeedback)}</div>` : ''}
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('server')} <span>Configured Servers</span></h3>
    <div class="settings-card">
      ${(s.mcpServers || []).map((m) => `<div class="settings-card-row mcp-server" style="border:0;border-radius:0;background:transparent">
        <div class="mcp-server-mark">${icon('server')}</div>
        <div class="mcp-server-copy">
          <span class="mcp-server-name">${esc(m.name)} <small style="color:var(--faint);font-family:var(--font-mono)">(${esc(m.transport)})</small></span>
          <span class="mcp-server-status">${esc(m.target)} · ${esc(m.status)}</span>
        </div>
        <button type="button" class="mcp-switch" role="switch" aria-checked="${m.enabled ? 'true' : 'false'}" data-action="toggle-mcp" data-name="${esc(m.name)}" data-enabled="${m.enabled ? '0' : '1'}"><span class="mcp-switch-thumb"></span></button>
        <button type="button" class="icon-button" data-action="remove-mcp" data-name="${esc(m.name)}" title="Remove MCP">${icon('trash2')}</button>
      </div>`).join('') || '<div class="settings-card-row explorer-empty">No MCP servers configured.</div>'}
    </div>`;
  }

  if (sec === 8) {
    const branches = s.gitBranches || [];
    const wts = s.gitWorktrees || [];
    return `<div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Active Git Branch</div>
          <div class="settings-section-description">Current branch: <strong>${esc(s.branch || 'local')}</strong> ${s.isWorktree ? '· linked worktree' : ''}</div>
        </div>
        <div style="display:flex;gap:8px;align-items:center">
          ${branches.length ? `<select class="control-input" style="height:30px;border:1px solid var(--border);background:var(--bg);padding:0 8px" data-action="checkout-branch">${branches.map((b) => `<option value="${esc(b.value)}" ${b.selected ? 'selected' : ''}>${esc(b.label)}</option>`).join('')}</select>` : ''}
          <button type="button" class="btn" style="margin:0" data-action="compact-context">Compact Context</button>
        </div>
      </div>
      <div class="settings-card-row">
        <div style="display:flex;gap:8px">
          <input id="settings-new-branch-input" class="control-input" placeholder="feature/new-branch-name" style="flex:1;min-width:0;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <button type="button" class="btn primary" style="margin:0" data-action="settings-checkout-new-branch">Create Branch</button>
        </div>
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('gitFork')} <span>Git Worktrees (${wts.length})</span></h3>
    <div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row">
        <div style="display:flex;gap:8px">
          <input id="settings-new-worktree-input" class="control-input" placeholder="Optional worktree name (leave blank for auto)..." style="flex:1;min-width:0;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <button type="button" class="btn" style="margin:0" data-action="settings-create-worktree">New Worktree</button>
        </div>
      </div>
      ${wts.map((w) => `<div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">${esc(w.name)} ${w.active ? '<span class="tab-badge" style="color:var(--ok,#4ade80)">active</span>' : ''} ${w.isMain ? '<span class="tab-badge">main</span>' : ''}</div>
          <div class="settings-section-description" style="font-family:var(--font-mono)">${esc(w.branch)} · ${esc(w.path)}</div>
        </div>
        <div style="display:flex;gap:6px">
          ${!w.active ? `<button type="button" class="btn" style="margin:0" data-action="switch-worktree" data-path="${esc(w.path)}">Switch</button>` : ''}
          ${!w.isMain ? `<button type="button" class="icon-button" data-action="remove-worktree" data-path="${esc(w.path)}" title="Remove worktree">${icon('trash2')}</button>` : ''}
        </div>
      </div>`).join('') || '<div class="settings-card-row explorer-empty">Open a git repository to manage worktrees.</div>'}
    </div>
    <h3 class="settings-card-heading">${icon('fileText')} <span>Repository Instructions</span></h3>
    <div class="settings-card">
      <div class="settings-card-row">
        <div style="display:flex;gap:8px;margin-bottom:8px;align-items:center">
          <select id="repo-instructions-file" class="control-input" style="width:160px;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 8px">
            <option value="WIGGLE.md" ${(s.repoInstructionsFile || 'WIGGLE.md') === 'WIGGLE.md' ? 'selected' : ''}>WIGGLE.md</option>
            <option value="AGENTS.md" ${s.repoInstructionsFile === 'AGENTS.md' ? 'selected' : ''}>AGENTS.md</option>
          </select>
          <span style="font-size:var(--font-size-label);color:var(--muted);flex:1">Project-wide guidance loaded into agent sessions.</span>
          <button type="button" class="btn primary" style="margin:0" data-action="save-repo-instructions">Save File</button>
        </div>
        <textarea id="repo-instructions-editor" class="settings-command-input control-input" placeholder="# Project guidelines, invariants, test commands..." style="min-height:130px;border:1px solid var(--border);background:var(--bg);padding:8px 10px;font-family:var(--font-mono)">${esc(s.repoInstructionsPreview || '')}</textarea>
        ${s.settingsFeedback ? `<div class="settings-status">${esc(s.settingsFeedback)}</div>` : ''}
      </div>
    </div>`;
  }

  if (sec === 9) {
    return `<div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row">
        <div class="settings-section-title" style="margin-bottom:8px">Create Workspace Skill</div>
        <div style="display:grid;gap:8px">
          <input id="skill-name-input" class="control-input" value="${esc(s.newSkillName)}" placeholder="skill-slug-name" style="width:100%;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <input id="skill-desc-input" class="control-input" value="${esc(s.newSkillDesc)}" placeholder="One-line description" style="width:100%;height:32px;border:1px solid var(--border);background:var(--bg);padding:0 10px" />
          <textarea id="skill-body-input" class="settings-command-input control-input" placeholder="# Skill Instructions..." style="border:1px solid var(--border);background:var(--bg);padding:8px 10px">${esc(s.newSkillBody)}</textarea>
          <div style="display:flex;justify-content:flex-end">
            <button type="button" class="btn primary" style="margin:0" data-action="create-skill">Create SKILL.md</button>
          </div>
        </div>
        ${s.settingsFeedback ? `<div class="settings-status">${esc(s.settingsFeedback)}</div>` : ''}
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('bookOpen')} <span>Available Skills</span></h3>
    <div class="settings-card">
      ${(s.skills || []).map((sk) => `<div class="settings-card-row settings-card-split">
        <div class="skill-result-info">
          <span class="skill-result-name">${esc(sk.name)} <span class="skill-badge">${esc(sk.scope)}</span></span>
          <span class="skill-result-meta">${esc(sk.description)}</span>
        </div>
        <button type="button" class="btn" style="margin:0" data-action="insert-skill-close" data-name="${esc(sk.name)}">Use</button>
      </div>`).join('') || '<div class="settings-card-row explorer-empty">No skills found in workspace.</div>'}
    </div>`;
  }

  if (sec === 10) {
    const shortcuts = [
      ['Ctrl + N', 'New chat session'],
      ['Ctrl + T', 'New top tab'],
      ['Ctrl + W', 'Close active tab'],
      ['Ctrl + B', 'Toggle project sidebar'],
      ['Ctrl + \\ / J', 'Toggle right workbench'],
      ['Ctrl + K', 'Open Command Palette (chats, files, models & actions)'],
      ['Ctrl + O', 'Open project switcher'],
      ['Ctrl + /', 'Focus prompt composer'],
      ['Ctrl + V', 'Attach screenshot/image from clipboard'],
      ['! <command>', 'Execute directly in interactive ConPTY shell'],
      ['/undo · /redo', 'Revert last turn snapshots or restore draft'],
    ];
    return `<div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Background Engine</div>
          <div class="settings-section-description">${esc(s.engineInfo)} · ${esc(s.status)}</div>
        </div>
        <button type="button" class="btn" style="margin:0" data-action="restart-engine">Restart Engine</button>
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('command')} <span>Keyboard Shortcuts & Commands</span></h3>
    <div class="settings-card">
      ${shortcuts.map(([k, d]) => `<div class="settings-card-row settings-card-split" style="padding:11px 16px;font-size:var(--font-size-ui)">
        <span style="color:var(--text)">${esc(d)}</span>
        <kbd class="wiggle-kbd">${esc(k)}</kbd>
      </div>`).join('')}
    </div>`;
  }

  if (sec === 11) {
    const updStatus = String(s.updateStatus || 'idle');
    const updVer = String(s.updateVersion || '');
    const updPct = Math.max(0, Math.min(100, Number(s.updateProgress) || 0));
    const hasUpdateObj = updStatus === 'available' || updStatus === 'downloading' || updStatus === 'verifying' || updStatus === 'ready' || updStatus === 'installing' || (updStatus === 'error' && Boolean(updVer));
    const updBusy = updStatus === 'checking' || updStatus === 'downloading' || updStatus === 'verifying' || updStatus === 'installing';
    const updSummary = updStatus === 'checking'
      ? 'Checking GitHub latest.json for updates…'
      : updStatus === 'up_to_date'
        ? `You are on the latest version (v${esc(s.appVersion || '1.3.0')}).`
        : updStatus === 'unavailable'
          ? 'No public latest.json manifest published on GitHub yet.'
          : updStatus === 'downloading'
            ? `Downloading v${esc(updVer)} (${updPct}%) — ${esc(s.updateSizeLabel || '')}`
            : updStatus === 'verifying'
              ? `Verifying v${esc(updVer)} checksum…`
              : updStatus === 'ready'
                ? `v${esc(updVer)} is downloaded and ready to install.`
                : updStatus === 'installing'
                  ? `Installing v${esc(updVer)}…`
                  : updStatus === 'available'
                    ? `Update v${esc(updVer)} is available.`
                    : updStatus === 'error'
                      ? `Update check failed: ${esc(s.updateError || 'unknown error')}`
                      : 'Automatically checks GitHub latest.json on every launch.';
    return `<div class="settings-card" style="margin-bottom:16px">
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Tervixa Wiggle Desktop</div>
          <div class="settings-section-description">Native WebView2 + Rust desktop client · Build v${esc(s.appVersion || '1.3.0')}</div>
        </div>
        <span class="tab-badge">v${esc(s.appVersion || '1.3.0')}</span>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Automatic Updates</div>
          <div class="settings-section-description">${updSummary}</div>
        </div>
        <div style="display:flex;gap:6px;flex-wrap:wrap;flex-shrink:0">
          ${hasUpdateObj ? `<button type="button" class="btn primary" style="margin:0" data-action="open-update-modal">${updStatus === 'ready' ? 'Install Update' : 'View Download'}</button>` : ''}
          <button type="button" class="btn" style="margin:0" data-action="check-for-updates"${updBusy ? ' disabled' : ''}>${updStatus === 'checking' ? 'Checking…' : 'Check for updates'}</button>
        </div>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Engine Runtime</div>
          <div class="settings-section-description" style="font-family:var(--font-mono);word-break:break-all">${esc(s.engineBinPath || s.engineInfo)}</div>
        </div>
        <button type="button" class="btn" style="margin:0" data-action="restart-engine">Restart</button>
      </div>
      <div class="settings-card-row settings-card-split">
        <div class="settings-card-copy">
          <div class="settings-section-title">Quick Folders</div>
          <div class="settings-section-description">Open Wiggle data, engine config, or binary directory in File Explorer.</div>
        </div>
        <div style="display:flex;gap:6px;flex-wrap:wrap">
          <button type="button" class="btn" style="margin:0" data-action="open-app-folder" data-kind="config">.wiggle</button>
          <button type="button" class="btn" style="margin:0" data-action="open-app-folder" data-kind="engine-config">engine config</button>
          <button type="button" class="btn" style="margin:0" data-action="open-app-folder" data-kind="engine">engine</button>
        </div>
      </div>
    </div>
    <h3 class="settings-card-heading">${icon('terminal')} <span>Engine Stderr Diagnostics</span></h3>
    <div class="settings-card">
      <div class="settings-card-row">
        <pre class="pty-stream" style="max-height:220px;overflow:auto;font-size:var(--font-size-caption);color:var(--muted)">${esc(s.stderrLog || 'No stderr output recorded from engine worker.')}</pre>
      </div>
    </div>`;
  }

  if (sec === 12) {
    return `<div class="settings-card">
      ${(s.archivedSessions || []).map((a) => `<div class="settings-card-row mcp-server" style="border:0;border-radius:0;background:transparent">
        <div class="mcp-server-copy">
          <span class="mcp-server-name">${esc(a.name)}</span>
          <span class="mcp-server-status">${esc(a.cwd)}</span>
        </div>
        <button type="button" class="btn" style="margin:0" data-action="restore-session" data-id="${a.id}">${icon('archiveRestore')} Restore</button>
        <button type="button" class="icon-button" data-action="delete-session" data-id="${a.id}" title="Delete permanently">${icon('trash2')}</button>
      </div>`).join('') || '<div class="settings-card-row explorer-empty">No archived conversations.</div>'}
    </div>`;
  }

  return '';
}

export function renderSettingsNav(s, settingsQuery = '') {
  const sec = s.settingsSection ?? 0;
  const q = (settingsQuery || '').trim().toLowerCase();
  const visibleCats = q
    ? SETTINGS_CATEGORIES.filter((c) =>
        c.label.toLowerCase().includes(q)
        || c.subtitle.toLowerCase().includes(q)
        || (c.keys || '').includes(q)
        || c.id === sec
      )
    : SETTINGS_CATEGORIES;
  return visibleCats.map((c) => `<button type="button" data-action="select-settings-section" data-sec="${c.id}" aria-current="${c.id === sec ? 'page' : 'false'}" style="display:flex;align-items:center;gap:10px">
    ${icon(c.icon)}
    <span>${esc(c.label)}</span>
  </button>`).join('');
}

export function renderSettingsContentInner(s) {
  const sec = s.settingsSection ?? 0;
  const meta = SETTINGS_CATEGORIES.find((c) => c.id === sec) || SETTINGS_CATEGORIES[0];
  return `<div class="settings-page-header">
    <h2>${esc(meta.label)}</h2>
    <p>${esc(meta.subtitle)}</p>
  </div>
  ${renderSettingsBody(s, sec)}`;
}

export function renderSettingsOverlay(s, settingsQuery = '') {
  if (!s.settingsOpen) return '';
  return `<div class="settings-page settings-embedded">
    <div class="settings-sidebar">
      <h1 style="margin:4px 10px 14px;font-size:var(--font-size-heading)">Settings</h1>
      <div class="files-search" style="margin:0 0 12px;padding:0 10px;border:1px solid var(--border);border-radius:var(--radius-md);background:var(--surface-2)">
        <input id="settings-search-input" class="control-input" placeholder="Search settings..." value="${esc(settingsQuery)}" style="height:30px;font-size:var(--font-size-ui)" />
      </div>
      <nav id="settings-nav-slot">${renderSettingsNav(s, settingsQuery)}</nav>
    </div>
    <div class="settings-content">
      <button type="button" class="icon-button quiet settings-close-btn" data-action="close-settings" aria-label="Close Settings" title="Close Settings (Esc)">${icon('x')}</button>
      <div id="settings-content-slot" class="settings-content-inner">${renderSettingsContentInner(s)}</div>
    </div>
  </div>`;
}

export function renderModals(s) {
  if (s.updateModalOpen) {
    const rawStatus = String(s.updateStatus || 'available');
    const status = ALLOWED_UPDATE_STATUSES.includes(rawStatus) ? rawStatus : 'available';
    const curVer = String(s.appVersion || '1.3.0');
    const nextVer = String(s.updateVersion || '');
    const pct = Math.max(0, Math.min(100, Number(s.updateProgress) || 0));
    const sizeLbl = String(s.updateSizeLabel || '');
    const assetName = String(s.updateAssetName || '');
    const notes = String(s.updateNotes || '').trim();
    const errText = String(s.updateError || '');
    const relUrl = String(s.updateReleaseUrl || 'https://github.com/Tervixa-corp/wigglecode/releases/latest');
    const countdown = Number(s.updateCountdown) || 0;
    const autoInst = Boolean(s.updateAutoInstall && status === 'ready' && countdown > 0);

    const headIcon = status === 'ready'
      ? icon('checkCircle')
      : status === 'error'
        ? icon('alertCircle')
        : status === 'verifying'
          ? icon('shieldCheck')
          : icon('download');

    const title = status === 'downloading'
      ? 'Downloading update'
      : status === 'verifying'
        ? 'Verifying update'
        : status === 'ready'
          ? 'Update ready to install'
          : status === 'installing'
            ? 'Installing update'
            : status === 'error'
              ? 'Update failed'
              : 'New update available';

    const statusLine = status === 'downloading'
      ? (sizeLbl || 'Connecting to GitHub releases…')
      : status === 'verifying'
        ? 'Validating SHA-256 integrity checksum…'
        : status === 'ready'
          ? (autoInst ? `Installing & restarting automatically in ${countdown}s…` : 'Verified and ready to install.')
          : status === 'installing'
            ? 'Applying update and restarting Wiggle…'
            : status === 'error'
              ? (errText || 'Could not complete the update download.')
              : (assetName || 'Ready to download from GitHub releases.');

    const barPct = status === 'verifying' || status === 'ready' || status === 'installing' ? 100 : pct;
    const isBusyAnim = status === 'downloading' || status === 'verifying' || status === 'installing';
    const pctText = status === 'verifying'
      ? 'CHECK'
      : status === 'installing'
        ? 'INSTALL'
        : status === 'error'
          ? 'ERR'
          : `${barPct}%`;

    const footActions = status === 'downloading'
      ? `<button type="button" class="btn" style="margin:0" data-action="dismiss-update-modal">Hide</button>
         <button type="button" class="btn" style="margin:0;color:var(--danger-text,#f87171);border-color:rgba(248,113,113,0.35)" data-action="cancel-update-download">Cancel</button>`
      : status === 'verifying'
        ? `<button type="button" class="btn" style="margin:0" data-action="dismiss-update-modal">Hide</button>`
        : status === 'ready'
          ? `<button type="button" class="btn" style="margin:0" data-action="dismiss-update-modal">Later</button>
             <button type="button" class="np-create-btn is-ready" data-action="install-update-now">Install &amp; Restart</button>`
          : status === 'installing'
            ? `<button type="button" class="np-create-btn" disabled aria-disabled="true">Restarting…</button>`
            : status === 'error'
              ? `${isSafeExternalUrl(relUrl) ? `<button type="button" class="btn" style="margin:0" data-ext-url="${esc(relUrl)}">${icon('externalLink')} Release Page</button>` : ''}
                 <button type="button" class="np-create-btn is-ready" data-action="start-update-download">Retry Download</button>`
              : `<button type="button" class="btn" style="margin:0" data-action="dismiss-update-modal">Later</button>
                 <button type="button" class="np-create-btn is-ready" data-action="start-update-download">Download &amp; Install</button>`;

    return `<div class="modal-backdrop np-modal-backdrop upd-modal-backdrop" data-action="dismiss-update-modal">
      <div class="np-modal-scrim" aria-hidden="true"></div>
      <div class="modal-panel np-modal-panel upd-modal-panel" role="dialog" aria-modal="true" aria-label="${esc(title)}">
        <div class="np-modal-head upd-modal-head">
          <div class="upd-head-left">
            <span class="upd-icon-badge is-${esc(status)}">${headIcon}</span>
            <div class="upd-head-copy">
              <h3 class="np-modal-title">${esc(title)}</h3>
              <div class="upd-version-line">
                <span class="upd-ver-pill">v${esc(curVer)}</span>
                ${nextVer ? `<span class="upd-ver-arrow">→</span><span class="upd-ver-pill is-next">v${esc(nextVer)}</span>` : ''}
              </div>
            </div>
          </div>
          ${status !== 'installing' ? `<button type="button" class="np-close-btn" data-action="dismiss-update-modal" aria-label="Close update dialog">${icon('x')}</button>` : ''}
        </div>
        <div class="np-modal-body upd-modal-body">
          <div class="upd-progress-block">
            <div class="upd-progress-meta">
              <span class="upd-status-text${status === 'error' ? ' is-error' : ''}">${esc(statusLine)}</span>
              <span class="upd-pct-text">${esc(pctText)}</span>
            </div>
            <div class="upd-progress-track" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${barPct}">
              <div class="upd-progress-fill${isBusyAnim ? ' is-animated' : ''}${status === 'error' ? ' is-error' : status === 'ready' ? ' is-ready' : ''}" style="width:${barPct}%"></div>
            </div>
            ${assetName && status !== 'error' ? `<div class="upd-asset-meta">${esc(assetName)}</div>` : ''}
          </div>
          ${notes ? `<div class="upd-notes-wrap">
            <div class="upd-notes-label">What&apos;s new</div>
            <details class="upd-notes-details">
              <summary class="upd-read-more">Read More</summary>
              <pre class="upd-notes-body">${esc(notes)}</pre>
            </details>
          </div>` : ''}
        </div>
        <div class="np-modal-foot upd-modal-foot">
          <span class="upd-source-hint">GitHub · latest.json</span>
          <div class="upd-foot-actions">${footActions}</div>
        </div>
      </div>
    </div>`;
  }

  if (s.attachmentPreviewOpen) {
    const fileTitle = String(s.attachmentPreviewTitle || 'Attachment');
    const meta = String(s.attachmentPreviewMeta || 'Attached copy — not the live file');
    const body = String(s.attachmentPreviewBody || '');
    return `<div class="modal-backdrop" data-action="close-attachment-preview">
      <div class="modal modal-panel attachment-preview-modal" role="dialog" aria-modal="true" aria-label="Attached copy (not the live file)">
        <div class="modal-head attachment-preview-head">
          <div class="modal-heading" style="min-width:0">
            <h3 class="modal-title" style="margin:0">Attached copy (not the live file)</h3>
            <div class="attachment-preview-subtitle">${esc(fileTitle)}</div>
          </div>
          <button type="button" class="icon-button" data-action="close-attachment-preview" aria-label="Close preview">${icon('x')}</button>
        </div>
        <div class="attachment-preview-meta">${esc(meta)}</div>
        <div class="modal-body attachment-preview-body">
          ${body ? `<pre class="md-pre attachment-preview-pre"><code>${esc(body)}</code></pre>` : '<div class="explorer-empty">No text content available to preview.</div>'}
        </div>
        <div class="modal-foot attachment-preview-foot">
          <span class="attachment-preview-note">Read-only snapshot</span>
          <div class="modal-actions">
            ${body ? `<button type="button" class="btn" style="margin:0" data-action="copy-text" data-text="${esc(body)}">${icon('copy')} Copy</button>` : ''}
            <button type="button" class="btn primary" style="margin:0" data-action="close-attachment-preview">Close</button>
          </div>
        </div>
      </div>
    </div>`;
  }

  if (s.deleteConfirmOpen) {
    const isProject = (s.deleteConfirmKind || '') === 'project';
    return `<div class="modal-backdrop" data-action="close-delete-confirm">
      <div class="modal modal-panel" style="max-width:360px;background:#2f2f33;border-radius:8px;padding:0">
        <div class="modal-body" style="display:flex;flex-direction:column;gap:8px;padding:16px">
          <h3 class="modal-title" style="margin:0">Are you sure</h3>
          ${isProject ? '<p style="margin:0;font-size:var(--font-size-ui);color:var(--muted)">This removes the project from Wiggle and deletes its .wiggle metadata folder. Your source code files stay on disk.</p>' : ''}
        </div>
        <div class="modal-foot" style="display:flex;justify-content:flex-end;gap:8px;padding:12px 16px">
          <button type="button" class="btn" data-action="close-delete-confirm" style="margin:0;color:#ff4d4f;border-color:#ff4d4f">Cancel</button>
          <button type="button" class="btn primary" data-action="confirm-delete" data-kind="${esc(s.deleteConfirmKind || '')}" data-target="${esc(s.deleteConfirmTarget || '')}" style="margin:0">Delete</button>
        </div>
      </div>
    </div>`;
  }

  if (s.newProjectOpen) {
    const tab = s.newProjectTab ?? 0;
    const tpl = s.newProjectTemplate || 'web';
    const rawName = (s.newProjectName || '').trim();
    const rawFolder = (s.newProjectFolder || '').trim();
    const canCreate = Boolean(rawName || rawFolder);
    const templates = [
      { id: 'web', label: 'Web App', desc: 'HTML, CSS & JS starter' },
      { id: 'python', label: 'Python', desc: 'main.py & README' },
      { id: 'node', label: 'Node.js', desc: 'package.json & index.js' },
      { id: 'rust', label: 'Rust CLI', desc: 'Cargo.toml & src/main.rs' },
    ];
    return `<div class="modal-backdrop np-modal-backdrop" data-action="close-new-project">
      <div class="np-modal-scrim" aria-hidden="true"></div>
      <div class="modal-panel np-modal-panel" role="dialog" aria-modal="true" aria-label="New project">
        <div class="np-modal-head">
          <h3 class="np-modal-title">New project</h3>
          <button type="button" class="np-close-btn" data-action="close-new-project" aria-label="Close">${icon('x')}</button>
        </div>
        <div class="np-modal-body">
          <div class="np-seg" role="tablist" aria-label="Project source">
            <button type="button" role="tab" aria-selected="${tab === 0 ? 'true' : 'false'}" class="np-seg-btn${tab === 0 ? ' is-active' : ''}" data-action="new-project-tab" data-tab="0">
              ${icon('plus')}
              <span>From scratch</span>
            </button>
            <button type="button" role="tab" aria-selected="${tab === 1 ? 'true' : 'false'}" class="np-seg-btn${tab === 1 ? ' is-active' : ''}" data-action="new-project-tab" data-tab="1">
              ${icon('layoutGrid')}
              <span>Template</span>
            </button>
          </div>
          ${tab === 1 ? `<div class="np-tpl-grid">
            ${templates.map((t) => `<button type="button" class="np-tpl-card${tpl === t.id ? ' is-active' : ''}" data-action="select-new-project-template" data-val="${t.id}">
              <span class="np-tpl-name">${esc(t.label)}</span>
              <span class="np-tpl-desc">${esc(t.desc)}</span>
            </button>`).join('')}
          </div>` : ''}
          <input id="new-project-name" class="np-name-input" type="text" placeholder="Project name" autocomplete="off" value="${esc(s.newProjectName || '')}" />
          <div class="np-folder-row">
            <button type="button" class="np-folder-btn${rawFolder ? ' has-folder' : ''}" data-action="pick-new-project-folder" title="${esc(rawFolder || 'Choose a folder on your PC')}">
              ${icon('folder')}
              <span class="np-folder-label">${esc(rawFolder || 'Choose folder')}</span>
            </button>
            ${rawFolder ? `<button type="button" class="np-folder-clear" data-action="clear-new-project-folder" title="Clear folder" aria-label="Clear folder">${icon('x')}</button>` : ''}
          </div>
        </div>
        <div class="np-modal-foot">
          <button type="button" id="new-project-create-btn" class="np-create-btn${canCreate ? ' is-ready' : ''}" data-action="create-new-project" ${canCreate ? '' : 'aria-disabled="true"'}>Create project</button>
        </div>
      </div>
    </div>`;
  }

  if (s.projectPickerOpen) {
    return `<div class="modal-backdrop" data-action="close-modals">
      <div class="modal modal-panel">
        <div class="modal-head">
          <div class="modal-heading">
            <h3 class="modal-title">Switch Workspace Folder</h3>
          </div>
          <button type="button" class="icon-button" data-action="close-modals">${icon('x')}</button>
        </div>
        <div class="modal-body">
          <div style="display:flex;flex-direction:column;gap:6px">
            ${(s.recentProjects || []).map((p) => `<button type="button" class="header-menu-item" data-action="select-project" data-path="${esc(p.value)}" style="border:1px solid var(--border);background:var(--surface-2)">
              ${icon('folderOpen')}
              <span style="font-weight:500">${esc(p.label)}</span>
              <span style="color:var(--faint);font-size:var(--font-size-label);margin-left:auto">${esc(p.description)}</span>
            </button>`).join('')}
          </div>
        </div>
        <div class="modal-foot" style="display:flex;justify-content:space-between;align-items:center">
          <span style="flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">Active: <code>${esc(s.workspaceFull)}</code></span>
          <div class="modal-actions">
            <button type="button" class="btn" style="margin:0" data-action="close-modals">Cancel</button>
            <button type="button" class="btn primary" style="margin:0" data-action="pick-project">Browse Folder...</button>
          </div>
        </div>
      </div>
    </div>`;
  }

  if (s.helpModalOpen) {
    return `<div class="modal-backdrop" data-action="close-modals">
      <div class="modal modal-panel">
        <div class="modal-head">
          <div class="modal-heading"><h3 class="modal-title">Keyboard Shortcuts & Tips</h3></div>
          <button type="button" class="icon-button" data-action="close-modals">${icon('x')}</button>
        </div>
        <div class="modal-body">
          <div style="display:grid;grid-template-columns:1fr auto;gap:10px 16px;font-size:var(--font-size-ui);align-items:center">
            <span>New chat session</span><kbd class="wiggle-kbd">Ctrl + N</kbd>
            <span>New top tab</span><kbd class="wiggle-kbd">Ctrl + T</kbd>
            <span>Close current tab</span><kbd class="wiggle-kbd">Ctrl + W</kbd>
            <span>Switch workspace folder</span><kbd class="wiggle-kbd">Ctrl + O</kbd>
            <span>Toggle project sidebar</span><kbd class="wiggle-kbd">Ctrl + B</kbd>
            <span>Toggle workbench drawer</span><kbd class="wiggle-kbd">Ctrl + \\</kbd>
            <span>Command Palette</span><kbd class="wiggle-kbd">Ctrl + K</kbd>
            ${(s.codeChatMode ?? 0) === 1 ? '' : `<span>Mention workspace file</span><kbd class="wiggle-kbd">@file</kbd>`}
            <span>Run slash command</span><kbd class="wiggle-kbd">${(s.codeChatMode ?? 0) === 1 ? '/compact · /clear · /model' : '/compact · /review · /model'}</kbd>
          </div>
        </div>
        <div class="modal-foot">
          <span style="color:var(--faint)">Press <kbd class="wiggle-kbd">Esc</kbd> anytime to close</span>
          <div class="modal-actions">
            <button type="button" class="btn primary" style="margin:0" data-action="close-modals">Done</button>
          </div>
        </div>
      </div>
    </div>`;
  }

  return '';
}
