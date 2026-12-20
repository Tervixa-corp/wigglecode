import { icon, extBadgeHtml, logoMarkSvg } from './icons.js';

export function esc(s) {
  return String(s ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export function isSafeExternalUrl(url) {
  return /^https?:\/\//i.test(String(url ?? '').trim());
}

function renderInlineFormatted(text) {
  const s = String(text ?? '');
  let out = '';
  let i = 0;
  while (i < s.length) {
    if (s[i] === '`') {
      const end = s.indexOf('`', i + 1);
      if (end > i + 1) {
        out += `<code class="md-inline">${esc(s.slice(i + 1, end))}</code>`;
        i = end + 1;
        continue;
      }
    }
    if (s[i] === '*' && s[i + 1] === '*') {
      const end = s.indexOf('**', i + 2);
      if (end > i + 2) {
        out += `<strong>${esc(s.slice(i + 2, end))}</strong>`;
        i = end + 2;
        continue;
      }
    }
    if (s[i] === '_' && s[i + 1] === '_') {
      const end = s.indexOf('__', i + 2);
      if (end > i + 2) {
        out += `<strong>${esc(s.slice(i + 2, end))}</strong>`;
        i = end + 2;
        continue;
      }
    }
    if (s[i] === '*' && s[i + 1] !== '*' && s[i + 1] !== ' ' && s[i + 1] !== undefined) {
      const end = s.indexOf('*', i + 1);
      if (end > i + 1 && s[end - 1] !== ' ') {
        out += `<em>${esc(s.slice(i + 1, end))}</em>`;
        i = end + 1;
        continue;
      }
    }
    if (s[i] === '[') {
      const close = s.indexOf(']', i + 1);
      if (close > i + 1 && s[close + 1] === '(') {
        let depth = 1;
        let p = close + 2;
        while (p < s.length && depth > 0) {
          if (s[p] === '(') depth += 1;
          else if (s[p] === ')') depth -= 1;
          if (depth > 0) p += 1;
        }
        if (depth === 0 && p > close + 2) {
          const label = s.slice(i + 1, close);
          const url = s.slice(close + 2, p).trim();
          if (isSafeExternalUrl(url)) {
            out += `<a href="#" data-ext-url="${esc(url)}">${esc(label)}</a>`;
          } else {
            out += esc(label);
          }
          i = p + 1;
          continue;
        }
      }
    }
    out += esc(s[i]);
    i += 1;
  }
  return out;
}

function renderInlineFallback(text) {
  return renderInlineFormatted(text);
}

function renderInlineSpans(item) {
  if (Array.isArray(item.inlineSpans) && item.inlineSpans.length > 0) {
    return item.inlineSpans
      .map((sp) => {
        if (sp.kind === 1) return `<strong>${esc(sp.text)}</strong>`;
        if (sp.kind === 2) return `<code class="md-inline">${esc(sp.text)}</code>`;
        if (sp.kind === 3) {
          const targetUrl = String(sp.url || sp.text || '').trim();
          if (isSafeExternalUrl(targetUrl)) {
            return `<a href="#" data-ext-url="${esc(targetUrl)}">${esc(sp.text)}</a>`;
          }
          return esc(sp.text);
        }
        return esc(sp.text);
      })
      .join('');
  }
  return renderInlineFallback(item.body);
}

function hashInlineKey(str) {
  let h = 5381;
  const s = String(str || '');
  for (let i = 0; i < s.length; i += 1) {
    h = ((h << 5) + h) ^ s.charCodeAt(i);
  }
  return (h >>> 0).toString(36);
}

function detectInlineArtifactKind(codeLang) {
  const lang = String(codeLang || '').trim().toLowerCase();
  if (lang === 'html' || lang === 'htm') return 'html';
  if (lang === 'svg') return 'svg';
  if (lang === 'mermaid' || lang === 'mmd') return 'mermaid';
  if (lang === 'csv') return 'csv';
  return '';
}

function buildInlineArtifactMeta(codeLang, codeBody) {
  const kind = detectInlineArtifactKind(codeLang);
  if (!kind) return null;
  const body = String(codeBody || '');
  const lines = body.split(/\r?\n/);
  const lineCount = lines.length;
  let title = 'Snippet';
  if (kind === 'html') {
    const m = body.match(/<title[^>]*>([^<]+)<\/title>/i);
    title = m && m[1].trim() ? m[1].trim().slice(0, 56) : 'HTML preview';
  } else if (kind === 'svg') {
    const m = body.match(/<title[^>]*>([^<]+)<\/title>/i);
    title = m && m[1].trim() ? m[1].trim().slice(0, 56) : 'SVG graphic';
  } else if (kind === 'mermaid') {
    const first = (lines.find((l) => l.trim() && !l.trim().startsWith('%%')) || '').trim().toLowerCase();
    if (/^sequencediagram\b/.test(first)) title = 'Sequence diagram';
    else if (/^(flowchart|graph)\b/.test(first)) title = 'Flowchart diagram';
    else title = 'Mermaid diagram';
  } else if (kind === 'csv') {
    const nonEmpty = lines.filter((l) => l.trim().length > 0).length;
    title = nonEmpty > 1 ? `CSV table (${nonEmpty - 1} rows)` : 'CSV table';
  }
  const id = `inline-${kind}-${hashInlineKey(`${kind}:${body}`)}`;
  return { id, kind, title, lineCount };
}

function artifactIconForKind(kind) {
  if (kind === 'html' || kind === 'svg') return 'code';
  if (kind === 'mermaid') return 'gitFork';
  if (kind === 'csv') return 'barChart';
  return 'fileText';
}

export function renderMarkdownDocument(rawMarkdown) {
  const lines = String(rawMarkdown ?? '').replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');
  const out = [];
  let i = 0;

  const isTableSep = (line) => /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(line || '');
  const splitTableCells = (line) => {
    let s = String(line || '').trim();
    if (s.startsWith('|')) s = s.slice(1);
    if (s.endsWith('|')) s = s.slice(0, -1);
    return s.split('|').map((c) => c.trim());
  };

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // Fenced code blocks
    const fence = trimmed.match(/^```([\w.+-]*)/);
    if (fence) {
      const lang = fence[1] || '';
      const codeLines = [];
      i += 1;
      while (i < lines.length && !/^\s*```/.test(lines[i])) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      const codeBody = codeLines.join('\n');
      out.push(`<div class="md-code">
        <div class="md-code-head">
          <span class="md-code-lang">${esc(lang || 'text')}</span>
          <button type="button" class="md-copy" data-action="copy-text" data-text="${esc(codeBody)}">Copy</button>
        </div>
        <pre class="md-pre"><code>${esc(codeBody)}</code></pre>
      </div>`);
      continue;
    }

    // Headings (# .. ######)
    const heading = trimmed.match(/^(#{1,6})\s+(.*)$/);
    if (heading) {
      const lvl = Math.min(4, Math.max(1, heading[1].length));
      out.push(`<h${lvl}>${renderInlineFormatted(heading[2].trim())}</h${lvl}>`);
      i += 1;
      continue;
    }

    // Horizontal rule
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      out.push('<hr />');
      i += 1;
      continue;
    }

    // Blockquote
    if (trimmed.startsWith('>')) {
      const quoteLines = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ''));
        i += 1;
      }
      out.push(`<blockquote>${quoteLines.map((ql) => renderInlineFormatted(ql)).join('<br />')}</blockquote>`);
      continue;
    }

    // GFM tables
    if (trimmed.includes('|') && i + 1 < lines.length && isTableSep(lines[i + 1])) {
      const headCells = splitTableCells(line);
      i += 2;
      const bodyRows = [];
      while (i < lines.length && lines[i].trim() && lines[i].includes('|')) {
        bodyRows.push(splitTableCells(lines[i]));
        i += 1;
      }
      out.push(`<div class="md-table-wrap"><table>
        <thead><tr>${headCells.map((c) => `<th>${renderInlineFormatted(c)}</th>`).join('')}</tr></thead>
        ${bodyRows.length ? `<tbody>${bodyRows.map((r) => `<tr>${r.map((c) => `<td>${renderInlineFormatted(c)}</td>`).join('')}</tr>`).join('')}</tbody>` : ''}
      </table></div>`);
      continue;
    }

    // Unordered list
    if (/^\s*[-*+]\s+/.test(line)) {
      const items = [];
      while (i < lines.length && /^\s*[-*+]\s+/.test(lines[i])) {
        const m = lines[i].match(/^(\s*)[-*+]\s+(.*)$/);
        const indent = Math.min(3, Math.floor((m ? m[1].length : 0) / 2));
        items.push(`<li${indent > 0 ? ` style="margin-left:${indent * 16}px"` : ''}>${renderInlineFormatted(m ? m[2] : lines[i])}</li>`);
        i += 1;
      }
      out.push(`<ul>${items.join('')}</ul>`);
      continue;
    }

    // Ordered list
    if (/^\s*\d+\.\s+/.test(line)) {
      const items = [];
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        const m = lines[i].match(/^(\s*)\d+\.\s+(.*)$/);
        const indent = Math.min(3, Math.floor((m ? m[1].length : 0) / 2));
        items.push(`<li${indent > 0 ? ` style="margin-left:${indent * 16}px"` : ''}>${renderInlineFormatted(m ? m[2] : lines[i])}</li>`);
        i += 1;
      }
      out.push(`<ol>${items.join('')}</ol>`);
      continue;
    }

    // Paragraph (stop before block starters)
    const paraLines = [];
    while (i < lines.length) {
      const cur = lines[i];
      const curTrim = cur.trim();
      if (
        !curTrim ||
        /^```/.test(curTrim) ||
        /^#{1,6}\s+/.test(curTrim) ||
        /^(-{3,}|\*{3,}|_{3,})$/.test(curTrim) ||
        curTrim.startsWith('>') ||
        /^\s*[-*+]\s+/.test(cur) ||
        /^\s*\d+\.\s+/.test(cur) ||
        (curTrim.includes('|') && i + 1 < lines.length && isTableSep(lines[i + 1]))
      ) {
        break;
      }
      paraLines.push(curTrim);
      i += 1;
    }
    if (paraLines.length) {
      out.push(`<p>${paraLines.map((pl) => renderInlineFormatted(pl)).join('<br />')}</p>`);
    } else {
      out.push(`<p>${renderInlineFormatted(trimmed)}</p>`);
      i += 1;
    }
  }

  return out.join('');
}

export function renderDiffRows(diffLines, filePath = '', diffComments = [], activeCommentTarget = '', activeCommentDraft = '', splitView = false) {
  if (!Array.isArray(diffLines) || !diffLines.length) return '';
  const commentMap = new Map();
  for (const dc of diffComments || []) {
    commentMap.set(dc.value, dc.description);
  }

  const renderInlineForTarget = (target, sideLabel = '') => {
    const saved = target ? commentMap.get(target) : null;
    const sideChip = sideLabel ? `<span class="tab-badge" style="padding:1px 6px;font-size:10px">${esc(sideLabel)}</span>` : '';
    let out = '';
    if (saved) {
      out += `<div class="diff-inline-comment">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:6px;font-size:var(--font-size-caption);color:var(--muted)">
          <span style="display:inline-flex;align-items:center;gap:6px">Review note ${sideChip}</span>
          <button type="button" class="btn" style="min-height:18px;margin:0;padding:0 5px" data-action="remove-diff-comment" data-target="${esc(target)}">×</button>
        </div>
        <div style="color:var(--text);margin-top:2px">${esc(saved)}</div>
      </div>`;
    }
    if (target && activeCommentTarget && activeCommentTarget === target) {
      out += `<div class="diff-inline-comment">
        <div style="display:flex;align-items:center;gap:6px;font-family:var(--font-mono);font-size:var(--font-size-caption);color:var(--faint);margin-bottom:4px"><span style="flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(target)}</span>${sideChip}</div>
        <textarea id="diff-comment-draft-input" class="control-input" placeholder="Write inline review comment..." style="width:100%;min-height:46px;border:1px solid var(--border);padding:6px 8px;font-size:var(--font-size-ui)">${esc(activeCommentDraft || '')}</textarea>
        <div style="display:flex;gap:6px;justify-content:flex-end;margin-top:6px">
          <button type="button" class="btn" style="min-height:24px;margin:0;padding:0 8px" data-action="cancel-diff-comment">Cancel</button>
          <button type="button" class="btn primary" style="min-height:24px;margin:0;padding:0 10px" data-action="save-diff-comment">Save</button>
        </div>
      </div>`;
    }
    return out;
  };

  if (splitView) {
    const pairs = [];
    let i = 0;
    while (i < diffLines.length) {
      const ln = diffLines[i];
      if (ln.kind === 3) {
        pairs.push({ hunk: ln });
        i += 1;
      } else if (ln.kind === 2) {
        const dels = [];
        const adds = [];
        while (i < diffLines.length && diffLines[i].kind === 2) { dels.push(diffLines[i]); i += 1; }
        while (i < diffLines.length && diffLines[i].kind === 1) { adds.push(diffLines[i]); i += 1; }
        const count = Math.max(dels.length, adds.length);
        for (let k = 0; k < count; k++) {
          pairs.push({ left: dels[k] || null, right: adds[k] || null });
        }
      } else if (ln.kind === 1) {
        pairs.push({ left: null, right: ln });
        i += 1;
      } else {
        pairs.push({ left: ln, right: ln });
        i += 1;
      }
    }
    return `<div class="md-pre diff"><div class="diff-split-grid">${pairs.map((p) => {
      if (p.hunk) {
        return `<div class="diff-split-cell hunk"><span></span><span>${esc(p.hunk.text || '')}</span><span></span></div>`;
      }
      const mkCell = (cell, side) => {
        if (!cell) {
          return { html: `<div class="diff-split-cell ${side}"><span></span><span></span><span></span></div>`, inline: '' };
        }
        const cls = cell.kind === 1 ? 'add' : cell.kind === 2 ? 'del' : '';
        const num = cell.lineNum > 0 ? cell.lineNum : '';
        const prefix = cell.kind === 1 ? '+' : cell.kind === 2 ? '-' : '';
        const target = filePath && cell.lineNum > 0 ? `${filePath}:${cell.lineNum} | ${prefix}${cell.text}` : '';
        const html = `<div class="diff-split-cell ${side} ${cls}">
          <span class="diff-line-num">${num}</span>
          <span>${esc((prefix ? prefix + ' ' : '') + (cell.text || ''))}</span>
          ${target ? `<button type="button" class="diff-line-comment-btn" data-action="start-diff-comment" data-target="${esc(target)}" title="Add inline diff comment">+</button>` : '<span></span>'}
        </div>`;
        return { html, inline: renderInlineForTarget(target, side === 'left' ? 'Original' : 'Updated') };
      };
      const left = mkCell(p.left, 'left');
      const right = mkCell(p.right, 'right');
      const leftTarget = p.left && filePath && p.left.lineNum > 0 ? `${filePath}:${p.left.lineNum} | ${p.left.kind === 1 ? '+' : p.left.kind === 2 ? '-' : ''}${p.left.text}` : '';
      const rightTarget = p.right && filePath && p.right.lineNum > 0 ? `${filePath}:${p.right.lineNum} | ${p.right.kind === 1 ? '+' : p.right.kind === 2 ? '-' : ''}${p.right.text}` : '';
      const sameTarget = leftTarget && leftTarget === rightTarget;
      const inlineHtml = sameTarget ? renderInlineForTarget(leftTarget) : (left.inline + right.inline);
      return left.html + right.html + inlineHtml;
    }).join('')}</div></div>`;
  }

  return `<div class="md-pre diff">${diffLines
    .map((line) => {
      const cls = line.kind === 1 ? 'add' : line.kind === 2 ? 'del' : line.kind === 3 ? 'hunk' : '';
      const num = line.lineNum > 0 ? line.lineNum : '';
      const prefix = line.kind === 1 ? '+' : line.kind === 2 ? '-' : '';
      const target = filePath && line.lineNum > 0 ? `${filePath}:${line.lineNum} | ${prefix}${line.text}` : '';
      return `<div class="diff-line-row ${cls}">
        <span class="diff-line-num">${num}</span>
        <span>${esc((prefix ? prefix + ' ' : '') + (line.text || ''))}</span>
        ${target ? `<button type="button" class="diff-line-comment-btn" data-action="start-diff-comment" data-target="${esc(target)}" title="Add inline diff comment">+</button>` : '<span></span>'}
      </div>${renderInlineForTarget(target)}`;
    })
    .join('')}</div>`;
}

function toolGlyphFor(item) {
  if (item.kind === 2) return icon('sparkles');
  if (item.kind === 4) return icon('terminal');
  if (item.kind === 5) {
    const path = item.filePath || item.subtitle || '';
    const dot = path.lastIndexOf('.');
    const ext = dot >= 0 ? path.slice(dot + 1) : '';
    return ext ? extBadgeHtml(ext, false) : icon('fileDiff');
  }
  const title = (item.title || '').toLowerCase();
  if (String(item.id || '').startsWith('grp_6_') || title.startsWith('explored')) return icon('files');
  if (title.includes('search') || title.includes('grep') || title.includes('find') || title.includes('glob')) return icon('search');
  if (title.includes('list') || title.includes('dir')) return icon('folder');
  if (title.includes('fetch') || title.includes('web')) return icon('globe');
  if (title.includes('compact')) return icon('sparkles');
  if (title.includes('edit') || title.includes('write') || title.includes('create')) {
    const path = item.filePath || item.subtitle || '';
    const dot = path.lastIndexOf('.');
    const ext = dot >= 0 ? path.slice(dot + 1) : '';
    return ext ? extBadgeHtml(ext, false) : icon('fileDiff');
  }
  if (item.filePath) {
    const dot = item.filePath.lastIndexOf('.');
    const ext = dot >= 0 ? item.filePath.slice(dot + 1) : '';
    if (ext) return extBadgeHtml(ext, false);
  }
  return icon('fileText');
}

function formatGroupBodyHtml(rawBody) {
  const chunks = String(rawBody || '').split(/\n{2,}/).filter((c) => c.trim());
  if (!chunks.length) return esc(rawBody);
  return chunks
    .map((chunk) => {
      const lines = chunk.split('\n');
      const head = lines[0] || '';
      const rest = lines.slice(1).join('\n');
      return `<div style="padding:3px 0">
        <div style="color:var(--text);font-weight:500">${esc(head)}</div>
        ${rest ? `<div style="color:var(--muted);margin-top:2px">${esc(rest)}</div>` : ''}
      </div>`;
    })
    .join('');
}

function expandRustGroupItem(item) {
  const isGrp = item && (item.groupCount > 1 || String(item.id || '').startsWith('grp_'));
  if (!isGrp || !item.body) return [item];
  const chunks = String(item.body).split(/\n{2,}/).map((c) => c.trim()).filter(Boolean);
  if (chunks.length <= 1) return [item];
  return chunks.map((chunk, idx) => {
    const lines = chunk.split('\n');
    const head = (lines[0] || '').trim();
    const rest = lines.slice(1).join('\n').trim();
    if (item.kind === 4) {
      const cleanCmd = head.replace(/^\$\s*/, '').replace(/\s+\[[^\]]+\]\s*$/, '').trim();
      return {
        ...item,
        id: item.id,
        groupCount: 1,
        title: cleanCmd || item.title,
        subtitle: '',
        body: rest || item.body,
        _subIdx: idx,
      };
    }
    const parts = head.split(/\s+·\s+/);
    const t = (parts[0] || head).trim();
    const sub = parts.slice(1).join(' · ').trim();
    return {
      ...item,
      id: item.id,
      groupCount: 1,
      title: t,
      subtitle: sub,
      filePath: sub && /[\\/.]/.test(sub) ? sub : '',
      body: rest || item.body,
      _subIdx: idx,
    };
  });
}

function cleanActionRowParts(item) {
  const cat = actCategory(item);
  const rawTitle = String(item.title || '').trim();
  const rawSub = String(item.subtitle || '').trim();
  const cleanSub = rawSub && !/^(running|done|failed|applied|execute|\d+\s+ops|\+\d+\s+-\d+)$/i.test(rawSub)
    ? rawSub
    : '';

  if (cat === 'cmd') {
    return { verb: item.running ? 'Running' : 'Ran', badge: '', target: 'command' };
  }

  if (cat === 'edit') {
    const path = String(item.filePath || cleanSub || rawTitle).replace(/^(Edited|Edit|Updated|Created|Wrote)\s+/i, '').trim();
    const base = path.split(/[\\/]/).pop() || path;
    const dot = base.lastIndexOf('.');
    const ext = dot > 0 ? base.slice(dot + 1) : '';
    return { verb: item.running ? 'Editing' : 'Edited', badge: ext ? extBadgeHtml(ext, false) : '', target: base || 'file' };
  }

  if (cat === 'read') {
    const low = rawTitle.toLowerCase();
    if (low.includes('web') && (low.includes('search') || low.includes('query'))) {
      return { verb: item.running ? 'Searching' : 'Searched', badge: '', target: 'the web' };
    }
    if (low.includes('fetch') || low.includes('web')) {
      return { verb: item.running ? 'Fetching' : 'Fetched', badge: '', target: 'web page' };
    }
    if (/^(search|grep|glob|find)/i.test(low) || low.includes('search') || low.includes('grep')) {
      return { verb: item.running ? 'Searching' : 'Searched', badge: '', target: 'files' };
    }
    const strippedTitle = rawTitle.replace(/^(Analyzed|Read|Inspect|View|Listed)\s+/i, '').trim();
    const isGenericRead = /^(read|inspect|view|list|glob|find|search|grep|execute)$/i.test(strippedTitle);
    const bodyPath = (String(item.body || '').match(/([A-Za-z0-9_.-]+\.[A-Za-z0-9]+)/) || [])[1] || '';
    const path = String(item.filePath || cleanSub || (!isGenericRead ? strippedTitle : '') || bodyPath || '').trim();
    const base = path.split(/[\\/]/).pop() || path;
    const dot = base.lastIndexOf('.');
    const ext = dot > 0 ? base.slice(dot + 1) : '';
    return { verb: item.running ? 'Analyzing' : 'Analyzed', badge: ext ? extBadgeHtml(ext, false) : '', target: base || 'file' };
  }

  const target = cleanSub && cleanSub.toLowerCase() !== rawTitle.toLowerCase() ? `${rawTitle} ${cleanSub}` : rawTitle;
  return { verb: '', badge: '', target };
}

function renderActivityRow(item, diffState = {}) {
  if (diffState?.isChatMode && item.kind !== 2) {
    // Chat mode: tool steps are one thin text line, never raw JSON or a diff.
    const { verb, target } = cleanActionRowParts(item);
    return `<div class="tool-row chat-tool-line"><div class="tool-row-head">
      ${verb ? `<span class="act-verb">${esc(verb)}</span>` : ''}
      <span class="act-name">${esc(target)}</span>
    </div></div>`;
  }
  if (item.kind === 2) {
    const justOpened = diffState.recentToggleKey === `block:${item.id}` ? ' just-opened' : '';
    return `<div class="reasoning${item.running ? ' live' : ''}">
      <button type="button" class="reasoning-head" data-action="toggle-block" data-id="${esc(item.id)}">
        <span class="act-verb">Thought</span>
        <span class="acts-caret${item.expanded ? ' open' : ''}">${icon('chevronRight')}</span>
      </button>
      ${item.expanded && item.body ? `<div class="reasoning-expanded${justOpened}"><div class="reasoning-text">${esc(item.body)}</div></div>` : ''}
    </div>`;
  }

  const diffs =
    item.diffAdded > 0 || item.diffRemoved > 0
      ? `<span class="adds">+${item.diffAdded}</span> <span class="dels">-${item.diffRemoved}</span>`
      : '';
  const { verb, badge, target } = cleanActionRowParts(item);
  const hasDetails = Boolean(item.body || (item.diffLines && item.diffLines.length));
  const diffPath = item.filePath || item.subtitle || '';
  const justOpened = diffState.recentToggleKey === `block:${item.id}` ? ' just-opened' : '';

  return `<div class="tool-row${item.expanded ? ' is-open' : ''}${item.failed ? ' is-error' : ''}">
    <button type="button" class="tool-row-toggle" data-action="toggle-block" data-id="${esc(item.id)}">
      <div class="tool-row-head">
        ${item.failed ? `<span class="tool-row-ico">${icon('xCircle')}</span>` : ''}
        ${verb ? `<span class="act-verb">${esc(verb)}</span>` : ''}
        ${badge ? `<span class="tool-row-ico">${badge}</span>` : ''}
        <span class="act-name">${esc(target)}</span>
        ${diffs}
        ${hasDetails ? `<span class="acts-caret${item.expanded ? ' open' : ''}">${icon('chevronRight')}</span>` : ''}
      </div>
    </button>
    ${
      item.expanded && hasDetails
        ? item.diffLines && item.diffLines.length
          ? `<div class="tool-row-details${justOpened}">${renderDiffRows(item.diffLines, diffPath, diffState.diffComments || [], diffState.diffCommentTarget || '', diffState.diffCommentDraft || '', Boolean(diffState.diffSplitView))}</div>`
          : `<div class="tool-row-details${justOpened}">${esc(item.body)}</div>`
        : ''
    }
  </div>`;
}

function renderProseSegment(item, ctx = {}) {
  if (item.isHeading) {
    const lvl = Math.min(4, Math.max(1, item.headingLevel || 2));
    return `<h${lvl}>${renderInlineSpans(item)}</h${lvl}>`;
  }
  if (item.codeBody) {
    if (ctx?.isChatMode) {
      const meta = buildInlineArtifactMeta(item.codeLang, item.codeBody);
      if (meta) {
        const lineLabel = `${meta.lineCount} ${meta.lineCount === 1 ? 'line' : 'lines'}`;
        return `<div class="artifact-inline-card is-inline-fence" role="button" tabindex="0" data-action="open-inline-artifact" data-id="${esc(meta.id)}" data-kind="${esc(meta.kind)}" data-title="${esc(meta.title)}" data-content="${esc(item.codeBody)}">
          <span class="artifact-inline-ico">${icon(artifactIconForKind(meta.kind))}</span>
          <div class="artifact-inline-meta">
            <div class="artifact-inline-title">${esc(meta.title)}</div>
            <div class="artifact-inline-sub">${esc(meta.kind.toUpperCase())} · ${esc(lineLabel)} · inline preview</div>
          </div>
          <div class="artifact-inline-actions">
            <button type="button" class="btn artifact-inline-btn" data-action="open-inline-artifact" data-id="${esc(meta.id)}" data-kind="${esc(meta.kind)}" data-title="${esc(meta.title)}" data-content="${esc(item.codeBody)}">Preview beside chat</button>
            <button type="button" class="md-copy artifact-inline-copy" data-action="copy-text" data-text="${esc(item.codeBody)}">Copy</button>
          </div>
        </div>`;
      }
    }
    return `<div class="md-code">
      <div class="md-code-head">
        <span class="md-code-lang">${esc(item.codeLang || 'text')}</span>
        <button type="button" class="md-copy" data-action="copy-text" data-text="${esc(item.codeBody)}">Copy</button>
      </div>
      <pre class="md-pre"><code>${esc(item.codeBody)}</code></pre>
    </div>`;
  }
  if (Array.isArray(item.tableRows) && item.tableRows.length > 0) {
    const headRows = item.tableRows.filter((r) => r.header);
    const bodyRows = item.tableRows.filter((r) => !r.header);
    return `<div class="md-table-wrap"><table>
      ${headRows.length ? `<thead>${headRows.map((r) => `<tr>${(r.cells || []).map((c) => `<th>${esc(c)}</th>`).join('')}</tr>`).join('')}</thead>` : ''}
      <tbody>${bodyRows.map((r) => `<tr>${(r.cells || []).map((c) => `<td>${esc(c)}</td>`).join('')}</tr>`).join('')}</tbody>
    </table></div>`;
  }
  if (item.leadCode || (!item.isHeading && item.headingLevel > 0)) {
    const pad = Math.max(0, (item.headingLevel || 0) - 1) * 18;
    return `<ul style="margin-bottom:4px;margin-left:${pad}px"><li>${item.leadCode ? `<code class="md-inline">${esc(item.leadCode)}</code> ` : ''}${renderInlineSpans(item)}</li></ul>`;
  }
  return `<p>${renderInlineSpans(item)}</p>`;
}

function isNonEmptyProseSeg(seg) {
  return Boolean(
    seg &&
      (seg.isHeading ||
        seg.codeBody ||
        (Array.isArray(seg.tableRows) && seg.tableRows.length > 0) ||
        seg.leadCode ||
        (seg.body || '').trim() ||
        (Array.isArray(seg.inlineSpans) && seg.inlineSpans.some((sp) => Boolean((sp.text || '').trim()))) ||
        (Array.isArray(seg.spans) && seg.spans.some((sp) => Boolean((sp.text || '').trim()))))
  );
}

function ccStarburstSvg() {
  return `<span class="cc-spark-svg" aria-hidden="true"><svg class="cc-starburst" viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><g class="cc-ray-a"><line x1="12" y1="2.5" x2="12" y2="7.5"/><line x1="12" y1="16.5" x2="12" y2="21.5"/><line x1="2.5" y1="12" x2="7.5" y2="12"/><line x1="16.5" y1="12" x2="21.5" y2="12"/></g><g class="cc-ray-b"><line x1="5.3" y1="5.3" x2="8.8" y2="8.8"/><line x1="15.2" y1="15.2" x2="18.7" y2="18.7"/><line x1="18.7" y1="5.3" x2="15.2" y2="8.8"/><line x1="8.8" y1="15.2" x2="5.3" y2="18.7"/></g><circle class="cc-starburst-core" cx="12" cy="12" r="2.2" fill="currentColor" stroke="none"/></svg></span>`;
}

function actCategory(a) {
  if (!a) return 'other';
  if (a.kind === 2) return 'thought';
  if (a.kind === 5) return 'edit';
  if (a.kind === 4) return 'cmd';
  const title = String(a.title || '').toLowerCase();
  const sub = String(a.subtitle || '').toLowerCase();
  if (sub === 'compact' || title.startsWith('agent ·') || title === 'subagent') {
    return 'other';
  }
  if (/artifact|create_artifact/.test(title)) {
    return 'artifact';
  }
  if (/follow-?ups|suggest_followups/.test(title)) {
    return 'followups';
  }
  if (/web_?search|web\s+search/.test(title)) {
    return 'websearch';
  }
  if (/web_?fetch|web\s+fetch/.test(title)) {
    return 'webfetch';
  }
  if (/\b(read|search|grep|glob|find|list|fetch|explor|analyz|inspect|view)\b/.test(title)) {
    return 'read';
  }
  if (/\b(edit|write|patch|modify|update|create|replace)\b/.test(title) || a.diffAdded > 0 || a.diffRemoved > 0) {
    return 'edit';
  }
  if (/\b(ran|run|bash|shell|cmd|command|exec|terminal)\b/.test(title)) {
    return 'cmd';
  }
  if (a.kind === 6) {
    return 'read';
  }
  return 'other';
}

function summarizeLiveActLine(nonProseActs, kind1Item, finalReplySegs) {
  if (kind1Item && /compact/i.test(kind1Item.title || '')) {
    return 'Compacting context…';
  }
  const active = [...nonProseActs].reverse().find((a) => a.running);
  if (active) {
    const cat = actCategory(active);
    if (cat === 'thought') return '';
    if (cat === 'edit') {
      const rawPath = String(active.filePath || active.title || '')
        .replace(/^(Edit|Create|Write|Patch|Update)\s+/i, '')
        .trim();
      const base = rawPath.split(/[\\/]/).pop() || rawPath;
      const short = base.length > 34 ? `${base.slice(0, 34)}…` : base;
      return short ? `Editing ${short}` : 'Editing file…';
    }
    if (cat === 'read') {
      const title = String(active.title || '');
      const target = String(active.filePath || active.subtitle || '').trim();
      const base = target.split(/[\\/]/).pop() || target;
      const short = base.length > 34 ? `${base.slice(0, 34)}…` : base;
      if (/search|grep|find/i.test(title)) return short ? `Searching ${short}` : 'Searching files…';
      if (/fetch|web/i.test(title)) return short ? `Fetching ${short}` : 'Fetching resource…';
      return short ? `Reading ${short}` : 'Reading files…';
    }
    if (cat === 'cmd') {
      const rawCmd = String(active.title || active.subtitle || '').trim();
      const short = rawCmd.length > 34 ? `${rawCmd.slice(0, 34)}…` : rawCmd;
      return short ? `Running ${short}` : 'Running command…';
    }
    const raw = String(active.title || '').trim();
    return raw.length > 34 ? `${raw.slice(0, 34)}…` : raw;
  }
  if (finalReplySegs.length > 0) {
    return 'Writing response…';
  }
  return '';
}

function renderFinishedTitle(kind1Item, nonProseActs) {
  if (kind1Item && kind1Item.title) {
    const raw = String(kind1Item.title).trim();
    if (/^Working for\s+/i.test(raw)) {
      return kind1Item.failed
        ? raw.replace(/^Working for\s+/i, 'Stopped after ')
        : raw.replace(/^Working for\s+/i, 'Worked for ');
    }
    if (/^Working\b/i.test(raw) && !kind1Item.failed) {
      return raw.replace(/^Working\b/i, 'Worked');
    }
    return raw;
  }
  const steps = nonProseActs.reduce((s, x) => s + (x.groupCount > 1 ? x.groupCount : 1), 0);
  return steps > 0 ? `Worked · ${steps} ${steps === 1 ? 'step' : 'steps'}` : 'Worked';
}

function extractElapsedShort(diffState) {
  const m = String(diffState?.elapsedLabel || '').match(/(?:\d+h\s+)?\d+m\s+\d+s|\d+s/);
  return m ? m[0].trim() : '';
}

export function renderFollowUpChips(followups, isChatMode = false, hadErrors = false) {
  const list = Array.isArray(followups) ? followups : [];
  if (!isChatMode && list.length === 0) return '';
  let chips = list;
  if (isChatMode) {
    const isDevLabel = (lbl) =>
      /^(diagnose\s*&\s*fix errors|review changes|run tests|explain next steps|check architecture|brainstorm follow-ups)$/i.test(
        String(lbl || '').trim()
      );
    const customChips = list.filter((f) => !isDevLabel(f?.label));
    if (customChips.length > 0) {
      chips = customChips;
    } else {
      const hasErrChip =
        hadErrors || list.some((f) => /diagnose\s*&\s*fix errors/i.test(String(f?.label || '')));
      chips = hasErrChip
        ? [
            { label: 'Explain what went wrong', prompt: 'Explain what went wrong above and suggest an alternative way forward.' },
            { label: 'Try another angle', prompt: 'Try a different approach to answer this cleanly.' },
            { label: 'Make it shorter', prompt: 'Summarize the key takeaway concisely.' },
          ]
        : [
            { label: 'Go deeper', prompt: 'Go deeper on the most important details and nuances above.' },
            { label: 'Make it shorter', prompt: 'Distill your response above into a shorter, clearer summary.' },
            { label: 'Try another angle', prompt: 'Approach this from a fresh angle or suggest creative alternatives.' },
          ];
    }
  }
  return `<div class="followup-chips">${chips
    .map(
      (f) =>
        `<button type="button" class="followup-chip" data-action="send-prompt" data-prompt="${esc(f.prompt)}">${icon('sparkles')}<span>${esc(f.label)}</span></button>`
    )
    .join('')}</div>`;
}

function formatAntigravityBatchLabel(expandedBatch) {
  const counts = { read: 0, cmd: 0, edit: 0, thought: 0, websearch: 0, webfetch: 0, artifact: 0, followups: 0, other: 0 };
  const order = [];
  for (const a of expandedBatch) {
    const c = actCategory(a);
    counts[c] = (counts[c] || 0) + 1;
    if (['read', 'cmd', 'edit', 'websearch', 'webfetch', 'artifact'].includes(c) && !order.includes(c)) {
      order.push(c);
    }
  }
  const anyRun = expandedBatch.some((x) => x.running);
  const phrases = order.map((c) => {
    if (c === 'websearch') return anyRun ? 'searching the web' : 'searched the web';
    if (c === 'webfetch') return anyRun ? 'fetching web page' : 'fetched web page';
    if (c === 'artifact') return anyRun ? 'creating artifact' : 'created artifact';
    if (c === 'read') {
      const v = anyRun ? 'exploring' : 'explored';
      return counts.read > 1 ? `${v} files` : `${v} file`;
    }
    if (c === 'cmd') {
      const v = anyRun ? 'running' : 'ran';
      return counts.cmd > 1 ? `${v} commands` : `${v} command`;
    }
    const v = anyRun ? 'editing' : 'edited';
    return counts.edit > 1 ? `${v} files` : `${v} file`;
  });
  if (!phrases.length) {
    if (counts.followups > 0 && counts.thought === 0) return 'Prepared follow-ups';
    return counts.thought > 0 ? 'Thinking' : `${anyRun ? 'Running' : 'Completed'} steps`;
  }
  const joined = phrases.join(', ');
  return joined.charAt(0).toUpperCase() + joined.slice(1);
}

function renderSubgroup(rawBatch, turnId, idx, diffState) {
  const expanded = rawBatch.flatMap(expandRustGroupItem);
  const label = formatAntigravityBatchLabel(expanded);
  if (diffState?.isChatMode) {
    // Chat mode: collapsed to one thin line ("Read 2 files"), never raw JSON.
    return `<div class="act-subgroup chat-tool-line" data-chat-tool-step="1"><span class="act-subgroup-label">${esc(label)}</span></div>`;
  }
  const firstId = rawBatch[0]?.id || `idx_${idx}`;
  const subgroupKey = `${turnId}:batch:${firstId}`;
  return `<details class="act-subgroup" data-subgroup-key="${esc(subgroupKey)}">
    <summary class="act-subgroup-sum">
      <span class="act-subgroup-label">${esc(label)}</span>
      <span class="act-subgroup-chev">${icon('chevronRight')}</span>
    </summary>
    <div class="act-subgroup-body">${expanded.map((x) => renderActivityRow(x, diffState)).join('')}</div>
  </details>`;
}

function getCalmChatStatusLabel(nonProseActs, finalReplySegs) {
  const active = [...nonProseActs].reverse().find((a) => a.running);
  if (active) {
    const cat = actCategory(active);
    const title = String(active.title || '').toLowerCase();
    if (cat === 'websearch' || (title.includes('web') && (title.includes('search') || title.includes('query')))) {
      return 'Searching the web…';
    }
    if (cat === 'webfetch' || title.includes('fetch')) {
      return 'Fetching web page…';
    }
    if (cat === 'artifact' || title.includes('artifact')) {
      return 'Drafting artifact…';
    }
    if (cat === 'thought') {
      return 'Thinking…';
    }
    return 'Thinking…';
  }
  if (Array.isArray(finalReplySegs) && finalReplySegs.length > 0) {
    return 'Writing response…';
  }
  return 'Thinking…';
}

function renderProgressTimeline(timeline, turnId, diffState) {
  const proseCtx = { isChatMode: Boolean(diffState?.isChatMode) };
  const out = [];
  let k = 0;
  while (k < timeline.length) {
    const item = timeline[k];
    if (item.kind === 3) {
      const proseGroup = [];
      while (k < timeline.length && timeline[k].kind === 3) {
        if (isNonEmptyProseSeg(timeline[k])) {
          proseGroup.push(timeline[k]);
        }
        k += 1;
      }
      if (proseGroup.length) {
        out.push(`<div class="act-inter-prose">${proseGroup.map((seg) => renderProseSegment(seg, proseCtx)).join('')}</div>`);
      }
      continue;
    }
    if (item.kind === 7) {
      out.push(`<div class="notice-card${item.failed ? ' is-error' : ''}">${esc(item.body)}</div>`);
      k += 1;
      continue;
    }
    // Group the entire continuous stretch of actions between narrative replies into one
    // collapsible Antigravity summary line ("Explored files, ran command, edited file >").
    const batchStart = k;
    const batch = [];
    while (k < timeline.length && timeline[k].kind !== 3 && timeline[k].kind !== 7) {
      batch.push(timeline[k]);
      k += 1;
    }
    if (batch.length > 0) {
      out.push(renderSubgroup(batch, turnId, batchStart, diffState));
    }
  }
  return out.join('');
}

function backtickFenceFor(body) {
  const matches = String(body || '').match(/`+/g) || [];
  let maxRun = 0;
  for (const m of matches) {
    if (m.length > maxRun) maxRun = m.length;
  }
  return '`'.repeat(Math.max(3, maxRun + 1));
}

function reconstructRawMarkdown(nonEmptySegs) {
  return nonEmptySegs
    .map((s) => {
      if (s.codeBody) {
        const fence = backtickFenceFor(s.codeBody);
        return `${fence}${s.codeLang || ''}\n${s.codeBody}\n${fence}`;
      }
      if (Array.isArray(s.tableRows) && s.tableRows.length > 0) {
        return s.tableRows
          .map((r) => `| ${(r.cells || []).join(' | ')} |`)
          .join('\n');
      }
      if (s.isHeading) {
        const hashes = '#'.repeat(Math.min(4, Math.max(1, s.headingLevel || 2)));
        return `${hashes} ${s.body || ''}`.trim();
      }
      if (s.leadCode) {
        return `- \`${s.leadCode}\` ${s.body || ''}`.trim();
      }
      return s.body || '';
    })
    .filter(Boolean)
    .join('\n\n');
}

export function buildConversationMarkdown(items, title = 'Chat', artifacts = []) {
  const allItems = (Array.isArray(items) ? items : []).filter((it) => !isCompactionItem(it));
  let out = `# ${String(title || 'Chat').trim() || 'Chat'}\n\n`;
  let i = 0;
  while (i < allItems.length) {
    const it = allItems[i];
    if (it.kind === 0) {
      const userBody = String(it.body || '').trim();
      if (userBody) {
        out += `## You\n\n${userBody}\n\n`;
      }
      i += 1;
      continue;
    }
    if (it.kind === 3) {
      const segs = [it];
      let j = i + 1;
      while (j < allItems.length && allItems[j].kind === 3 && (allItems[j].turnId || 0) === (it.turnId || 0)) {
        segs.push(allItems[j]);
        j += 1;
      }
      const md = reconstructRawMarkdown(segs.filter(isNonEmptyProseSeg)).trim();
      if (md) {
        out += `## Wiggle\n\n${md}\n\n`;
      }
      i = j;
      continue;
    }
    i += 1;
  }
  const artList = Array.isArray(artifacts) ? artifacts : [];
  if (artList.length > 0) {
    out += '---\n\n## Artifacts\n\n';
    for (const a of artList) {
      const kind = String(a?.kind || 'markdown').toLowerCase();
      const artTitle = String(a?.title || 'Artifact').trim() || 'Artifact';
      const content = String(a?.content || '');
      const fence = backtickFenceFor(content);
      out += `### ${artTitle} (${kind})\n\n${fence}${kind}\n${content}\n${fence}\n\n`;
    }
  }
  return out.trimEnd() + '\n';
}

function renderSourcesStrip(sources) {
  const list = (Array.isArray(sources) ? sources : []).filter((src) => isSafeExternalUrl(src?.url));
  if (!list.length) return '';
  return `<div class="chat-sources-row">${list.slice(0, 6).map((src) => {
    const rawUrl = String(src.url || '').trim();
    let host = rawUrl;
    try { host = new URL(rawUrl).hostname.replace(/^www\./, ''); } catch {}
    const title = String(src.title || host);
    return `<button type="button" class="chat-source-pill" data-action="open-source-url" data-url="${esc(rawUrl)}" title="${esc(rawUrl)}">${icon('globe')}<span>${esc(host)} · ${esc(title)}</span></button>`;
  }).join('')}</div>`;
}

function renderArtifactCardsHtml(artifacts) {
  const list = Array.isArray(artifacts) ? artifacts : [];
  if (!list.length) return '';
  return list.map((a) => {
    const kind = String(a.kind || 'markdown').toLowerCase();
    const content = String(a.content || '');
    return `<div class="artifact-inline-card" role="button" tabindex="0" data-action="open-artifact" data-id="${esc(a.id)}">
    <span class="artifact-inline-ico">${icon(artifactIconForKind(kind))}</span>
    <div class="artifact-inline-meta">
      <div class="artifact-inline-title">${esc(a.title || 'Artifact')}</div>
      <div class="artifact-inline-sub">${esc(kind.toUpperCase())} snapshot · open beside chat</div>
    </div>
    <div class="artifact-inline-actions">
      <button type="button" class="btn artifact-inline-btn" data-action="open-artifact" data-id="${esc(a.id)}">Preview beside chat</button>
      ${content ? `<button type="button" class="md-copy artifact-inline-copy" data-action="copy-text" data-text="${esc(content)}">Copy</button>` : ''}
    </div>
  </div>`;
  }).join('');
}

function renderAssistantArticle(segs, diffState = {}) {
  const nonEmptySegs = segs.filter(isNonEmptyProseSeg);
  if (!nonEmptySegs.length) return '';
  const isChatMode = Boolean(diffState?.isChatMode);
  const fullText = reconstructRawMarkdown(nonEmptySegs);
  const lastSeg = nonEmptySegs[nonEmptySegs.length - 1];
  const fb = lastSeg.feedback || 0;
  const turnId = nonEmptySegs[0].turnId || 0;
  const isLastTurn = turnId > 0 && turnId === Number(diffState?.lastTurnId || 0);
  const showSendPlan = isChatMode && (
    nonEmptySegs.some((s) => Boolean(s.codeBody || s.isHeading || (Array.isArray(s.tableRows) && s.tableRows.length))) ||
    fullText.length >= 160 ||
    /\n\s*(?:\d+\.|[-*])\s+/.test(fullText)
  );
  const sourcesHtml = isChatMode && isLastTurn ? renderSourcesStrip(diffState?.chatSources) : '';
  const artifactsHtml = isChatMode && isLastTurn ? renderArtifactCardsHtml(diffState?.chatArtifacts) : '';
  return `<article class="msg assistant" role="article" tabindex="0"${isChatMode ? ' data-chat-mode="1"' : ''}>
    <div class="prose">${nonEmptySegs.map((seg) => renderProseSegment(seg, { isChatMode })).join('')}</div>
    ${artifactsHtml}
    ${sourcesHtml}
    <div class="msg-footer">
      <div class="msg-actions msg-feedback-pill">
        <button type="button" class="msg-copy" title="Copy response" data-action="copy-text" data-text="${esc(fullText)}">${icon('copy')}</button>
        ${isLastTurn && !diffState?.isBusy ? `<button type="button" class="msg-copy chat-regen-btn" title="Regenerate response" data-action="regenerate-reply">${icon('refreshCw')}</button>` : ''}
        ${showSendPlan ? `<button type="button" class="msg-copy chat-to-code-btn" title="Send this plan to a new Code mode chat" data-action="send-plan-to-code" data-text="${esc(fullText)}">${icon('code')}<span>Send this plan to a code chat</span></button>` : ''}
        <button type="button" class="msg-feedback${fb === 1 ? ' active' : ''}" title="Helpful" data-action="thumbs" data-id="${esc(lastSeg.id)}" data-vote="1">${icon('thumbsUp')}</button>
        <button type="button" class="msg-feedback${fb === -1 ? ' active' : ''}" title="Needs work" data-action="thumbs" data-id="${esc(lastSeg.id)}" data-vote="-1">${icon('thumbsDown')}</button>
        ${turnId > 0 ? `<button type="button" class="msg-copy msg-fork" title="Fork session from here" data-action="fork-turn" data-turn="${turnId}">${icon('gitFork')}</button>` : ''}
      </div>
    </div>
  </article>`;
}

function renderTurnGroup(turnItems, diffState, html) {
  const kind1Item = turnItems.find((x) => x.kind === 1) || null;
  const bodyItems = turnItems.filter((x) => x.kind !== 1);
  const turnId = (kind1Item && kind1Item.turnId) || (turnItems[0] && turnItems[0].turnId) || 0;
  const nonProseActs = bodyItems.filter((x) => x.kind === 2 || x.kind === 4 || x.kind === 5 || x.kind === 6);
  const isTurnRunning = Boolean((kind1Item && kind1Item.running) || nonProseActs.some((a) => a.running));

  // Split at the last real tool call / notice (ignoring trailing kind === 2 thoughts)
  // so a full summary followed by a brief thought + closing line is never swallowed.
  let lastToolIdx = -1;
  for (let idx = bodyItems.length - 1; idx >= 0; idx -= 1) {
    const k = bodyItems[idx].kind;
    if (k === 4 || k === 5 || k === 6 || k === 7) {
      lastToolIdx = idx;
      break;
    }
  }
  const afterLastTool = bodyItems.slice(lastToolIdx + 1);
  const trailingProse = afterLastTool.filter((x) => x.kind === 3 && isNonEmptyProseSeg(x));
  const trailingThoughts = afterLastTool.filter((x) => x.kind === 2);
  const toolsFinished = !nonProseActs.some((a) => a.running);
  const separateTrailing = trailingProse.length > 0 && (!isTurnRunning || toolsFinished);

  const finalReplySegs = separateTrailing ? trailingProse : [];
  const progressTimeline = separateTrailing
    ? [...bodyItems.slice(0, lastToolIdx + 1), ...trailingThoughts]
    : bodyItems;
  const hasProgress = progressTimeline.some((x) => x.kind !== 3 || isNonEmptyProseSeg(x));

  const isExpanded = kind1Item
    ? Boolean(kind1Item.expanded)
    : (isTurnRunning || nonProseActs.some((a) => !a.hiddenByTurn));
  const open = isTurnRunning ? Boolean(kind1Item ? kind1Item.expanded : true) : isExpanded;
  const justOpened = diffState.recentToggleKey === `turn:${turnId}` ? ' just-opened' : '';

  const hasWorkOrReply = hasProgress || finalReplySegs.length > 0;
  const showActsBlock =
    isTurnRunning ||
    hasProgress ||
    Boolean(kind1Item && kind1Item.failed) ||
    (!finalReplySegs.length && Boolean(kind1Item));

  const showLiveElapsed = isTurnRunning && diffState?.isBusy !== false && diffState?.showLiveElapsed !== false;
  const elapsedShort = showLiveElapsed ? extractElapsedShort(diffState) : '';
  const liveElapsedHtml = elapsedShort ? `<span class="acts-live-elapsed">${esc(elapsedShort)}</span>` : '';

  const isChatMode = Boolean(diffState?.isChatMode);
  const calmStatusLabel = isChatMode && isTurnRunning ? getCalmChatStatusLabel(nonProseActs, finalReplySegs) : '';

  if (showActsBlock) {
    const timelineHtml = open && hasProgress ? renderProgressTimeline(progressTimeline, turnId, diffState) : '';
    const showHeadRow = !isTurnRunning || !hasWorkOrReply;
    let headRowHtml = '';
    if (showHeadRow) {
      const headInner = isTurnRunning
        ? (isChatMode
            ? `<span class="chat-thinking-dot" aria-hidden="true"></span><span class="acts-label chat-thinking-label" data-cc-static="1">${esc(calmStatusLabel)}</span>`
            : `${ccStarburstSvg()}<span class="acts-label cc-live-action cc-shimmer-word ai-whimsy-word" data-text="Pondering…">Pondering…</span>`)
        : `<span class="acts-label">${esc(renderFinishedTitle(kind1Item, nonProseActs))}</span>${
            hasProgress ? `<span class="acts-caret${open ? ' open' : ''}">${icon('chevronRight')}</span>` : ''
          }`;
      const toggleTag = turnId > 0 && !isTurnRunning
        ? `<button type="button" class="acts-toggle" data-action="toggle-turn-group" data-turn="${turnId}">${headInner}</button>`
        : `<div class="acts-toggle">${headInner}</div>`;
      headRowHtml = `<div class="acts-head-row">${toggleTag}${isTurnRunning ? liveElapsedHtml : ''}</div>`;
    }

    html.push(`<div class="acts${isTurnRunning ? ' is-live' : ''}${open ? ' is-open' : ''}">
      ${headRowHtml}
      ${timelineHtml ? `<div class="acts-list${justOpened}">${timelineHtml}</div>` : ''}
    </div>`);
  }

  const replyHtml = renderAssistantArticle(finalReplySegs, diffState);
  if (replyHtml) {
    html.push(replyHtml);
  }

  if (isTurnRunning && hasWorkOrReply) {
    if (isChatMode) {
      html.push(`<div class="acts-live-foot chat-thinking-foot"><span class="chat-thinking-dot" aria-hidden="true"></span><span class="chat-thinking-label" data-cc-static="1">${esc(calmStatusLabel)}</span>${liveElapsedHtml}</div>`);
    } else {
      html.push(`<div class="acts-live-foot">${ccStarburstSvg()}<span class="cc-shimmer-word ai-whimsy-word" data-text="Cogitating…">Cogitating…</span>${liveElapsedHtml}</div>`);
    }
  }

  if (!isTurnRunning && !diffState?.isChatMode) {
    const editItems = bodyItems.filter((x) => x.kind === 5);
    const editedFiles = new Set(editItems.map((x) => String(x.filePath || '').trim()).filter(Boolean));
    const filesChangedCount = editedFiles.size || editItems.length;
    const turnAdds = kind1Item && kind1Item.diffAdded > 0
      ? kind1Item.diffAdded
      : editItems.reduce((s, x) => s + (x.diffAdded || 0), 0);
    const turnDels = kind1Item && kind1Item.diffRemoved > 0
      ? kind1Item.diffRemoved
      : editItems.reduce((s, x) => s + (x.diffRemoved || 0), 0);
    if (filesChangedCount > 0 || turnAdds > 0 || turnDels > 0) {
      const n = filesChangedCount || 1;
      const diffPart = turnAdds > 0 || turnDels > 0
        ? `<span class="acts-files-diff"><span class="adds">+${turnAdds}</span> <span class="dels">-${turnDels}</span></span>`
        : '';
      html.push(`<div class="acts-files-bar">
        <div class="acts-files-meta">
          ${icon('fileDiff')}
          <span class="acts-files-label">${n} ${n === 1 ? 'file' : 'files'} changed</span>
          ${diffPart}
        </div>
        <button type="button" class="acts-files-review" data-action="switch-right-tab" data-id="3">Review</button>
      </div>`);
    }
  }
}

function isCompactionItem(item) {
  if (!item) return false;
  const sub = String(item.subtitle || '').toLowerCase();
  const title = String(item.title || '').toLowerCase();
  const body = String(item.body || '').toLowerCase();
  if (sub === 'compact') return true;
  if ((item.kind === 1 || item.kind === 4 || item.kind === 5 || item.kind === 6) && /\bcompact(ing|ed)?\s+context\b/.test(title)) return true;
  if (item.kind === 7 && /\b(context\s+compacted|compacting\s+context|compacted\s+context|session\s+compact)/.test(`${title} ${body}`)) return true;
  return false;
}

export function renderTranscriptBlocks(items, diffState = {}) {
  const allItems = (Array.isArray(items) ? items : []).filter((it) => !isCompactionItem(it));
  if (!allItems.length) return [];
  const lastTurnId = allItems.reduce((mx, it) => Math.max(mx, Number(it?.turnId) || 0), 0);
  diffState = { ...diffState, lastTurnId };

  let lastRunningIdx = -1;
  for (let k = allItems.length - 1; k >= 0; k -= 1) {
    if (allItems[k]?.running) {
      lastRunningIdx = k;
      break;
    }
  }

  const html = [];
  let i = 0;
  while (i < allItems.length) {
    const it = allItems[i];
    if (it.kind === 0) {
      html.push(`<article class="msg user" role="article" tabindex="0">
        ${it.subtitle ? `<div class="msg-time" style="margin-bottom:4px">${esc(it.subtitle)}</div>` : ''}
        <div class="bubble">${esc(it.body)}</div>
        <div class="msg-footer">
          <div class="msg-actions">
            <button type="button" class="msg-copy" title="Copy prompt" data-action="copy-text" data-text="${esc(it.body)}">${icon('copy')}</button>
            <button type="button" class="msg-copy" title="Edit in composer" data-action="edit-user" data-text="${esc(it.body)}" data-turn="${it.turnId || 0}">${icon('pencil')}</button>
            ${it.turnId > 0 && !diffState?.isChatMode ? `<button type="button" class="msg-copy msg-revert" title="Revert files to before this turn" data-action="revert-turn" data-turn="${it.turnId}">${icon('rotateCcw')}</button>` : ''}
          </div>
        </div>
      </article>`);
      i += 1;
      continue;
    }

    if (it.kind === 7) {
      html.push(`<div class="notice-card${it.failed ? ' is-error' : ''}">${esc(it.body)}</div>`);
      i += 1;
      continue;
    }

    const turnId = it.turnId || 0;
    if (turnId > 0) {
      let j = i + 1;
      while (j < allItems.length && allItems[j].turnId === turnId && allItems[j].kind !== 0) {
        j += 1;
      }
      while (j > i + 1 && allItems[j - 1].kind === 7) {
        j -= 1;
      }
      const turnSlice = allItems.slice(i, j);
      const showLiveElapsed = lastRunningIdx === -1 || (lastRunningIdx >= i && lastRunningIdx < j);
      renderTurnGroup(turnSlice, { ...diffState, showLiveElapsed }, html);
      i = j;
      continue;
    }

    if (it.kind === 3) {
      const segs = [it];
      let j = i + 1;
      while (j < allItems.length && allItems[j].kind === 3 && (allItems[j].turnId || 0) <= 0) {
        segs.push(allItems[j]);
        j += 1;
      }
      const replyHtml = renderAssistantArticle(segs, diffState);
      if (replyHtml) html.push(replyHtml);
      i = j;
      continue;
    }

    if (it.kind === 1) {
      const turnSlice = [it];
      let j = i + 1;
      while (j < allItems.length && (allItems[j].turnId || 0) <= 0 && [2, 3, 4, 5, 6].includes(allItems[j].kind)) {
        turnSlice.push(allItems[j]);
        j += 1;
      }
      const showLiveElapsed = lastRunningIdx === -1 || (lastRunningIdx >= i && lastRunningIdx < j);
      renderTurnGroup(turnSlice, { ...diffState, showLiveElapsed }, html);
      i = j;
      continue;
    }

    html.push(`<div class="acts-list">${renderActivityRow(it, diffState)}</div>`);
    i += 1;
  }

  return html;
}

export function renderTranscript(items, diffState = {}) {
  return renderTranscriptBlocks(items, diffState).join('');
}
