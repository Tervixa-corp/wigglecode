/* Tervixa Wiggle — In-App Browser Agent Runtime
 *
 * Injected into every page of Wiggle's embedded WebView2 Browser pane via
 * wry's initialization script (and re-used inside evaluate calls). It gives
 * the AI agent:
 *   - a unique animated "Wiggle Ace" cursor overlay (closed shadow DOM, CSP-safe)
 *   - a robust snapshot of interactive elements tagged with [data-wiggle-ref="eN"]
 *   - full actuation: click / right-click / double-click / hover / type / press
 *     key / select option / check / scroll / evaluate
 *   - console error + dialog capture and page readiness/scroll telemetry.
 */
(function () {
  'use strict';
  if (window.__wiggleAgent) return;

  var REF_ATTR = 'data-wiggle-ref';
  var INTERACTIVE =
    'a[href],button,input,textarea,select,summary,[contenteditable="true"],[contenteditable=""],' +
    '[tabindex]:not([tabindex="-1"]),[role="button"],[role="link"],[role="textbox"],[role="searchbox"],' +
    '[role="checkbox"],[role="radio"],[role="combobox"],[role="listbox"],[role="option"],[role="tab"],' +
    '[role="menuitem"],[role="switch"],[role="slider"],h1,h2,h3,h4,img[alt]';

  /* ------------------------------------------------------------------ */
  /* Telemetry hooks: console errors + native dialogs                    */
  /* ------------------------------------------------------------------ */
  if (!window.__wiggleConsoleErrors) window.__wiggleConsoleErrors = [];
  try {
    var pushErr = function (m) {
      var arr = window.__wiggleConsoleErrors;
      if (arr.length > 40) arr.shift();
      arr.push(String(m).slice(0, 300));
    };
    var origErr = console.error;
    console.error = function () {
      try { pushErr(Array.prototype.map.call(arguments, String).join(' ')); } catch (_) {}
      return origErr.apply(console, arguments);
    };
    window.addEventListener('error', function (e) { pushErr((e && (e.message || (e.error && e.error.message))) || 'runtime error'); });
    window.addEventListener('unhandledrejection', function (e) {
      var r = e && e.reason;
      pushErr(r && r.message ? r.message : (r || 'unhandled rejection'));
    });
  } catch (_) {}

  if (!window.__wiggleDialogs) window.__wiggleDialogs = [];
  try {
    var pushDialog = function (kind, msg) {
      var d = window.__wiggleDialogs;
      if (d.length > 20) d.shift();
      d.push(kind + ': ' + String(msg == null ? '' : msg).slice(0, 200));
    };
    window.alert = function (m) { pushDialog('alert', m); };
    window.confirm = function (m) { pushDialog('confirm', m); return true; };
    window.prompt = function (m, def) { pushDialog('prompt', m); return def === undefined ? '' : String(def); };
  } catch (_) {}

  /* ------------------------------------------------------------------ */
  /* Helper utilities                                                    */
  /* ------------------------------------------------------------------ */
  function clean(s) {
    return String(s == null ? '' : s).replace(/\s+/g, ' ').trim();
  }

  function cssEscape(v) {
    if (window.CSS && typeof window.CSS.escape === 'function') return window.CSS.escape(String(v));
    return String(v).replace(/["\\]/g, '\\$&');
  }

  function activeDeep() {
    var a = document.activeElement;
    while (a && a.shadowRoot && a.shadowRoot.activeElement) a = a.shadowRoot.activeElement;
    return a;
  }

  function collectDeep(selector) {
    var out = [];
    var rootsSeen = 0;
    var walk = function (root) {
      if (!root || rootsSeen > 40) return;
      rootsSeen++;
      var list;
      try { list = root.querySelectorAll(selector); } catch (_) { list = []; }
      for (var i = 0; i < list.length; i++) {
        if (out.indexOf(list[i]) < 0) out.push(list[i]);
      }
      var all;
      try { all = root.querySelectorAll('*'); } catch (_) { all = []; }
      for (var j = 0; j < all.length; j++) {
        var el = all[j];
        if (el.shadowRoot) walk(el.shadowRoot);
      }
    };
    walk(document);
    return out;
  }

  function isVisible(el) {
    if (!el || typeof el.getBoundingClientRect !== 'function') return false;
    var r = el.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return false;
    var cs;
    try { cs = getComputedStyle(el); } catch (_) { return true; }
    if (!cs || cs.display === 'none' || cs.visibility === 'hidden' || cs.visibility === 'collapse' || cs.opacity === '0') return false;
    if (typeof el.checkVisibility === 'function') {
      try { if (!el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return false; } catch (_) {}
    }
    return true;
  }

  function roleFor(el) {
    var explicit = el.getAttribute && el.getAttribute('role');
    if (explicit) return explicit;
    var tag = (el.tagName || '').toLowerCase();
    if (tag === 'a') return el.hasAttribute('href') ? 'link' : 'generic';
    if (tag === 'button' || tag === 'summary') return 'button';
    if (tag === 'textarea') return 'textbox';
    if (tag === 'select') return 'combobox';
    if (tag === 'input') {
      var t = (el.getAttribute('type') || 'text').toLowerCase();
      if (t === 'checkbox') return 'checkbox';
      if (t === 'radio') return 'radio';
      if (t === 'submit' || t === 'button' || t === 'reset' || t === 'image') return 'button';
      if (t === 'file') return 'file';
      if (t === 'range') return 'slider';
      if (t === 'search') return 'searchbox';
      return 'textbox';
    }
    if (/^h[1-6]$/.test(tag)) return 'heading';
    if (tag === 'img') return 'img';
    if (el.isContentEditable) return 'textbox';
    return tag || 'element';
  }

  function labelFor(el) {
    var tag = (el.tagName || '').toLowerCase();
    var text = '';
    try {
      if (tag === 'input' || tag === 'textarea' || tag === 'select') {
        if (el.labels && el.labels.length) {
          text = Array.prototype.map.call(el.labels, function (l) { return l.innerText || l.textContent || ''; }).join(' ');
        }
      }
      if (!text) text = el.getAttribute('aria-label') || '';
      if (!text) {
        var labelledBy = el.getAttribute('aria-labelledby');
        if (labelledBy) {
          text = labelledBy.split(/\s+/).map(function (id) {
            var ref = document.getElementById(id);
            return ref ? (ref.innerText || ref.textContent || '') : '';
          }).join(' ');
        }
      }
      if (!text) text = el.getAttribute('placeholder') || '';
      if (!text) text = el.getAttribute('title') || '';
      if (!text && tag === 'img') text = el.getAttribute('alt') || '';
      if (!text && tag === 'input' && /^(submit|button|reset)$/i.test(el.getAttribute('type') || '')) text = el.value || '';
      if (!text && /^(input|textarea|select)$/.test(tag)) text = el.getAttribute('name') || el.id || '';
      if (!text) text = el.innerText || el.textContent || '';
    } catch (_) {}
    text = clean(text);
    if (!text) text = clean(el.getAttribute('value') || '');
    return text.slice(0, 90);
  }

  /* ------------------------------------------------------------------ */
  /* Unique agent cursor overlay ("Wiggle Ace")                          */
  /* ------------------------------------------------------------------ */
  var CURSOR_CSS = [
    '.stage{position:absolute;inset:0;overflow:hidden;pointer-events:none}',
    '.trail{position:absolute;left:0;top:0;width:9px;height:9px;margin:-4.5px 0 0 -4.5px;border-radius:50%;',
    'background:radial-gradient(circle,rgba(34,211,238,.8) 0%,rgba(139,92,246,.35) 45%,rgba(139,92,246,0) 72%);',
    'opacity:0;transition:transform 560ms cubic-bezier(.22,1,.36,1),opacity 320ms ease}',
    '.stage.is-on .trail{opacity:1}',
    '.trail.t1{width:11px;height:11px;margin:-5.5px 0 0 -5.5px;transition-delay:35ms}',
    '.trail.t2{width:8px;height:8px;margin:-4px 0 0 -4px;transition-delay:80ms;opacity:.75}',
    '.trail.t3{width:5px;height:5px;margin:-2.5px 0 0 -2.5px;transition-delay:130ms;opacity:.55}',
    '.cursor{position:absolute;left:0;top:0;width:0;height:0;opacity:0;',
    'transition:transform 460ms cubic-bezier(.22,1,.36,1),opacity 220ms ease;will-change:transform}',
    '.stage.is-on .cursor{opacity:1}',
    '.arrow{position:absolute;left:-4px;top:-4px;width:32px;height:32px;transform-origin:4px 4px;',
    'filter:drop-shadow(0 0 4px rgba(167,139,250,.95)) drop-shadow(0 0 12px rgba(34,211,238,.65)) drop-shadow(0 2px 3px rgba(2,6,23,.55))}',
    '.orbit{position:absolute;left:-19px;top:-19px;width:38px;height:38px;border-radius:50%;',
    'border:2px solid transparent;border-top-color:rgba(34,211,238,.95);border-right-color:rgba(167,139,250,.9);',
    'border-bottom-color:rgba(236,72,153,.55);opacity:0;transition:opacity 180ms ease}',
    '.stage.is-on .orbit{opacity:.95;animation:wg-orbit 1.5s linear infinite}',
    '@keyframes wg-orbit{to{transform:rotate(360deg)}}',
    '.tag{position:absolute;left:26px;top:24px;display:flex;align-items:center;gap:5px;padding:4px 10px 4px 8px;',
    'border-radius:999px;font:600 11px/1.25 "Segoe UI",system-ui,-apple-system,sans-serif;letter-spacing:.03em;color:#fff;',
    'background:linear-gradient(115deg,rgba(124,58,237,.96),rgba(14,165,233,.96) 58%,rgba(236,72,153,.94));',
    'box-shadow:0 4px 18px rgba(56,189,248,.42),inset 0 0 0 1px rgba(255,255,255,.3);white-space:nowrap;',
    'max-width:280px;overflow:hidden;text-overflow:ellipsis}',
    '.tag .spark{flex:0 0 auto;width:7px;height:7px;border-radius:50%;background:#fff;',
    'box-shadow:0 0 8px #fff;animation:wg-pulse 1.2s ease-in-out infinite}',
    '@keyframes wg-pulse{0%,100%{opacity:1;transform:scale(1)}50%{opacity:.4;transform:scale(.7)}}',
    '.bubble{position:absolute;left:0;top:0;opacity:0;max-width:260px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;',
    'font:500 11px/1.35 ui-monospace,Consolas,"Cascadia Mono",Menlo,monospace;color:#e0f2fe;',
    'background:rgba(8,12,24,.93);border:1px solid rgba(56,189,248,.5);border-radius:8px;padding:5px 9px;',
    'box-shadow:0 8px 24px rgba(2,6,23,.55),inset 0 0 0 1px rgba(139,92,246,.2);transform:translate(24px,44px);',
    'transition:opacity 180ms ease}',
    '.bubble.is-on{opacity:1}',
    '.bubble .caret{display:inline-block;width:1px;height:11px;margin-left:2px;background:#7dd3fc;',
    'vertical-align:-1px;animation:wg-blink .85s steps(1) infinite}',
    '@keyframes wg-blink{50%{opacity:0}}',
    '.ripple{position:absolute;width:16px;height:16px;margin:-8px 0 0 -8px;border-radius:50%;',
    'border:2px solid rgba(34,211,238,.95);box-shadow:0 0 14px rgba(34,211,238,.8),inset 0 0 9px rgba(139,92,246,.6)}',
    '.ripple.rr{border-color:rgba(244,114,182,.95);box-shadow:0 0 14px rgba(244,114,182,.8),inset 0 0 9px rgba(139,92,246,.6)}'
  ].join('');

  var ARROW_SVG =
    '<svg class="arrow" viewBox="0 0 30 30" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">' +
    '<defs><linearGradient id="wg-ace-grad" x1="0" y1="0" x2="1" y2="1">' +
    '<stop offset="0" stop-color="#d8ccff"/><stop offset="0.42" stop-color="#8b5cf6"/>' +
    '<stop offset="1" stop-color="#22d3ee"/></linearGradient></defs>' +
    '<path d="M4.2 2.6 L25.4 12.4 L15.1 15.6 L10.9 26 Z" fill="url(#wg-ace-grad)" stroke="#ffffff" ' +
    'stroke-width="1.7" stroke-linejoin="round"/>' +
    '<circle cx="7.8" cy="8" r="1.7" fill="#ffffff" opacity=".9"/></svg>';

  var stage = null;
  var cursorEl = null;
  var arrowEl = null;
  var orbitEl = null;
  var tagEl = null;
  var tagTextEl = null;
  var bubbleEl = null;
  var bubbleTextEl = null;
  var trailEls = [];
  var cursorPos = { x: -200, y: -200 };
  var cursorShown = false;
  var idleTimer = 0;

  function ensureStage() {
    if (stage && stage.isConnected) return true;
    var root = document.documentElement;
    if (!root) return false;
    var host = document.createElement('div');
    host.setAttribute('aria-hidden', 'true');
    host.style.setProperty('position', 'fixed', 'important');
    host.style.setProperty('inset', '0', 'important');
    host.style.setProperty('pointer-events', 'none', 'important');
    host.style.setProperty('z-index', '2147483647', 'important');
    host.style.setProperty('overflow', 'hidden', 'important');
    host.style.setProperty('contain', 'layout style', 'important');
    var shadow = host.attachShadow({ mode: 'closed' });
    try {
      var sheet = new CSSStyleSheet();
      sheet.replaceSync(CURSOR_CSS);
      shadow.adoptedStyleSheets = [sheet];
    } catch (_) {
      try { var st = document.createElement('style'); st.textContent = CURSOR_CSS; shadow.appendChild(st); } catch (__) {}
    }
    stage = document.createElement('div');
    stage.className = 'stage';
    stage.innerHTML =
      '<div class="trail t3"></div><div class="trail t2"></div><div class="trail t1"></div>' +
      '<div class="cursor">' + ARROW_SVG +
      '<div class="orbit"></div><div class="tag"><span class="spark"></span><span class="tag-text">Wiggle</span></div></div>' +
      '<div class="bubble"><span class="bubble-text"></span><span class="caret"></span></div>';
    shadow.appendChild(stage);
    root.appendChild(host);
    cursorEl = stage.querySelector('.cursor');
    arrowEl = stage.querySelector('.arrow');
    orbitEl = stage.querySelector('.orbit');
    tagEl = stage.querySelector('.tag');
    tagTextEl = stage.querySelector('.tag-text');
    bubbleEl = stage.querySelector('.bubble');
    bubbleTextEl = stage.querySelector('.bubble-text');
    trailEls = Array.prototype.slice.call(stage.querySelectorAll('.trail'));
    cursorShown = false;
    return true;
  }

  function placeCursor() {
    if (!cursorEl) return;
    var t = 'translate3d(' + cursorPos.x + 'px,' + cursorPos.y + 'px,0)';
    cursorEl.style.transform = t;
    for (var i = 0; i < trailEls.length; i++) trailEls[i].style.transform = t;
    if (bubbleEl) {
      bubbleEl.style.left = cursorPos.x + 'px';
      bubbleEl.style.top = cursorPos.y + 'px';
    }
  }

  function scheduleIdleHide() {
    if (idleTimer) clearTimeout(idleTimer);
    idleTimer = setTimeout(function () {
      if (stage) {
        stage.classList.remove('is-on');
        if (bubbleEl) bubbleEl.classList.remove('is-on');
      }
      cursorShown = false;
    }, 3200);
  }

  function moveCursor(x, y, label) {
    if (!ensureStage()) return;
    x = Math.round(Number(x) || 0);
    y = Math.round(Number(y) || 0);
    if (!cursorShown) {
      if (cursorEl) cursorEl.style.transition = 'none';
      for (var i = 0; i < trailEls.length; i++) trailEls[i].style.transition = 'none';
    }
    cursorPos = { x: x, y: y };
    placeCursor();
    if (tagTextEl) tagTextEl.textContent = label || 'Wiggle';
    stage.classList.add('is-on');
    if (!cursorShown) {
      cursorShown = true;
      requestAnimationFrame(function () {
        if (cursorEl) cursorEl.style.transition = '';
        for (var j = 0; j < trailEls.length; j++) trailEls[j].style.transition = '';
      });
    }
    scheduleIdleHide();
  }

  function popArrow() {
    if (!arrowEl || typeof arrowEl.animate !== 'function') return;
    try {
      arrowEl.animate(
        [{ transform: 'scale(1)' }, { transform: 'scale(.74) rotate(-6deg)' }, { transform: 'scale(1)' }],
        { duration: 240, easing: 'cubic-bezier(.22,1,.36,1)' }
      );
    } catch (_) {}
  }

  function ripple(x, y, rightClick) {
    if (!stage || typeof stage.appendChild !== 'function') return;
    x = Math.round(Number(x) || 0);
    y = Math.round(Number(y) || 0);
    var r = document.createElement('div');
    r.className = 'ripple' + (rightClick ? ' rr' : '');
    r.style.left = x + 'px';
    r.style.top = y + 'px';
    stage.appendChild(r);
    if (typeof r.animate === 'function') {
      try {
        var anim = r.animate(
          [
            { transform: 'scale(.25)', opacity: 0.95 },
            { transform: 'scale(4.4)', opacity: 0 }
          ],
          { duration: 520, easing: 'cubic-bezier(.16,1,.3,1)' }
        );
        anim.onfinish = function () { if (r.parentNode) r.parentNode.removeChild(r); };
        setTimeout(function () { if (r.parentNode) r.parentNode.removeChild(r); }, 900);
        return;
      } catch (_) {}
    }
    setTimeout(function () { if (r.parentNode) r.parentNode.removeChild(r); }, 500);
  }

  function showBubble(text) {
    if (!ensureStage() || !bubbleEl) return;
    bubbleTextEl.textContent = clean(text).slice(0, 90);
    bubbleEl.classList.add('is-on');
    placeCursor();
  }

  function hideBubble() {
    if (bubbleEl) bubbleEl.classList.remove('is-on');
  }

  /* ------------------------------------------------------------------ */
  /* Snapshot (accessibility-style tree + telemetry)                     */
  /* ------------------------------------------------------------------ */
  function snapshot(opts) {
    opts = opts || {};
    var max = parseInt(opts.max_elements, 10);
    if (!max || isNaN(max)) max = 140;
    max = Math.min(Math.max(max, 5), 300);

    var stale = collectDeep('[' + REF_ATTR + ']');
    for (var s = 0; s < stale.length; s++) {
      try { stale[s].removeAttribute(REF_ATTR); } catch (_) {}
    }

    var nodes = collectDeep(INTERACTIVE);
    var lines = [];
    var idx = 0;
    var focusedRef = '';
    var active = activeDeep();
    for (var i = 0; i < nodes.length && idx < max; i++) {
      var el = nodes[i];
      var tag = (el.tagName || '').toLowerCase();
      if (tag === 'input' && (el.getAttribute('type') || '').toLowerCase() === 'hidden') continue;
      if (!isVisible(el)) continue;
      idx++;
      var ref = 'e' + idx;
      try { el.setAttribute(REF_ATTR, ref); } catch (_) {}
      var role = roleFor(el);
      var name = labelFor(el);
      var flags = [];
      if (tag === 'input' || tag === 'textarea' || tag === 'select') {
        var v = '';
        try {
          v = (tag === 'select' && el.selectedOptions && el.selectedOptions[0]) ? el.selectedOptions[0].textContent : el.value;
        } catch (_) {}
        if (v && (role === 'textbox' || role === 'searchbox' || role === 'combobox')) {
          flags.push('value="' + clean(v).slice(0, 60) + '"');
        }
      }
      if (el.checked) flags.push('checked');
      if (el.disabled) flags.push('disabled');
      if (el === active) { flags.push('focused'); focusedRef = 'ref=' + ref; }
      if (tag === 'a') {
        var href = el.getAttribute('href');
        if (href && href.charAt(0) !== '#') flags.push('href="' + clean(href).slice(0, 70) + '"');
      }
      lines.push('[ref=' + ref + '] ' + role + ' "' + name + '"' + (flags.length ? ' {' + flags.join(', ') + '}' : ''));
    }
    if (!focusedRef && active) {
      var aRef = (active.getAttribute && active.getAttribute(REF_ATTR)) || '';
      if (aRef) focusedRef = 'ref=' + aRef;
      else if ((active.tagName || '').toLowerCase() === 'body') focusedRef = 'body';
    }

    var bodyText = '';
    try {
      var body = document.body || document.documentElement;
      bodyText = clean(body ? (body.innerText || body.textContent) : '').slice(0, 3500);
    } catch (_) {}
    var de = document.documentElement;
    var pageScroll = {
      x: Math.round(window.scrollX || window.pageXOffset || 0),
      y: Math.round(window.scrollY || window.pageYOffset || 0),
      width: de ? de.scrollWidth : 0,
      height: de ? de.scrollHeight : 0,
      viewportWidth: window.innerWidth || 0,
      viewportHeight: window.innerHeight || 0
    };
    return {
      ok: true,
      url: String(location.href || ''),
      title: String(document.title || ''),
      readyState: String(document.readyState || 'complete'),
      tree: lines.join('\n'),
      text: bodyText,
      consoleErrors: (window.__wiggleConsoleErrors || []).slice(-15),
      dialogs: (window.__wiggleDialogs || []).slice(-5),
      scroll: pageScroll,
      focused: focusedRef || 'none'
    };
  }

  function inspect(opts) {
    try {
      return snapshot(opts);
    } catch (err) {
      return { ok: false, error: String(err) };
    }
  }

  function actionResult(message, extra) {
    var snap = inspect({});
    if (!snap.ok) return { ok: true, message: message, url: String(location.href || ''), title: String(document.title || ''), tree: '', text: '', consoleErrors: [], dialogs: [], extra: extra || null };
    snap.message = message;
    if (extra) {
      for (var k in extra) {
        if (Object.prototype.hasOwnProperty.call(extra, k)) snap[k] = extra[k];
      }
    }
    return snap;
  }

  function fail(message) {
    return { ok: false, error: String(message || 'Unknown browser actuation error') };
  }

  /* ------------------------------------------------------------------ */
  /* Target resolution                                                   */
  /* ------------------------------------------------------------------ */
  function matchByText(label) {
    var needle = clean(label).toLowerCase();
    if (!needle) return null;
    var candidates = collectDeep(INTERACTIVE);
    var best = null;
    var bestScore = 99;
    var bestArea = Infinity;
    for (var i = 0; i < candidates.length; i++) {
      var el = candidates[i];
      if (!isVisible(el)) continue;
      var name = labelFor(el).toLowerCase();
      var text = clean(el.innerText || el.textContent || '').toLowerCase();
      var score = -1;
      if (name === needle) score = 0;
      else if (text === needle) score = 1;
      else if (name.indexOf(needle) >= 0) score = 2;
      else if (text.indexOf(needle) >= 0) score = 3;
      if (score < 0) continue;
      var r = el.getBoundingClientRect();
      var area = r.width * r.height;
      if (score < bestScore || (score === bestScore && area < bestArea)) {
        best = el;
        bestScore = score;
        bestArea = area;
      }
    }
    return best;
  }

  function resolveTarget(t) {
    t = t || {};
    var ref = t.ref || '';
    if (ref) {
      var cleanRef = String(ref).replace(/^ref=/, '');
      var found = collectDeep('[' + REF_ATTR + '="' + cssEscape(cleanRef) + '"]')[0];
      if (found) return { el: found };
      return { error: 'Element ref "' + cleanRef + '" was not found (the page may have changed). Run wiggle_browser_inspect for fresh refs.' };
    }
    var selector = t.selector || '';
    if (selector) {
      selector = String(selector);
      if (selector.indexOf('ref=') === 0) return resolveTarget({ ref: selector.slice(4) });
      if (selector.indexOf('text=') === 0) {
        var byText = matchByText(selector.slice(5));
        return byText ? { el: byText } : { error: 'No element matched text "' + selector.slice(5) + '".' };
      }
      try {
        var el = document.querySelector(selector) || collectDeep(selector)[0];
        if (el) return { el: el };
      } catch (err) {
        return { error: 'Invalid selector "' + selector + '": ' + err };
      }
      return { error: 'No element matched selector "' + selector + '".' };
    }
    var label = t.label || '';
    if (label) {
      var matched = matchByText(label);
      return matched ? { el: matched } : { error: 'No element matching "' + label + '" was found. Run wiggle_browser_inspect to see available refs.' };
    }
    return { error: '' };
  }

  function centerOf(el) {
    try { el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); }
    catch (_) { try { el.scrollIntoView(); } catch (__) {} }
    var r = el.getBoundingClientRect();
    return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2), rect: r };
  }

  function focusEl(el) {
    try { if (el && typeof el.focus === 'function') el.focus({ preventScroll: true }); } catch (_) {}
  }

  function fireInput(el, text) {
    try {
      el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: text == null ? null : String(text) }));
    } catch (_) {
      el.dispatchEvent(new Event('input', { bubbles: true }));
    }
  }

  function fireChange(el) {
    el.dispatchEvent(new Event('change', { bubbles: true, composed: true }));
  }

  function isEditable(el) {
    if (!el || !el.tagName) return false;
    var tag = el.tagName.toLowerCase();
    if (tag === 'textarea') return !el.disabled && !el.readOnly;
    if (tag === 'input') {
      var t = (el.getAttribute('type') || 'text').toLowerCase();
      if (/^(button|submit|reset|checkbox|radio|file|image|range|color)$/.test(t)) return false;
      return !el.disabled && !el.readOnly;
    }
    return el.isContentEditable === true;
  }

  function nativeValueSetter(el) {
    var proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    var desc = Object.getOwnPropertyDescriptor(proto, 'value');
    return desc && desc.set ? desc.set : null;
  }

  function setNativeValue(el, value, withChange) {
    var setter = nativeValueSetter(el);
    if (setter) setter.call(el, value);
    else el.value = value;
    fireInput(el, value);
    if (withChange) fireChange(el);
  }

  function insertTextInto(el, text) {
    text = String(text);
    if (el.isContentEditable) {
      focusEl(el);
      var ok = false;
      try { ok = document.execCommand('insertText', false, text); } catch (_) { ok = false; }
      if (!ok) {
        el.textContent = (el.textContent || '') + text;
        fireInput(el, text);
      }
      return true;
    }
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') {
      if (!isEditable(el)) return false;
      var setter = nativeValueSetter(el);
      var cur = el.value == null ? '' : String(el.value);
      var start = null;
      var end = null;
      try { start = el.selectionStart; end = el.selectionEnd; } catch (_) {}
      var next;
      if (typeof start === 'number' && typeof end === 'number') {
        next = cur.slice(0, start) + text + cur.slice(end);
      } else {
        next = cur + text;
      }
      if (setter) setter.call(el, next); else el.value = next;
      if (typeof start === 'number') {
        try { var p = start + text.length; el.setSelectionRange(p, p); } catch (_) {}
      }
      fireInput(el, text);
      return true;
    }
    return false;
  }

  /* ------------------------------------------------------------------ */
  /* Keyboard simulation                                                 */
  /* ------------------------------------------------------------------ */
  function parseKey(key) {
    var parts = String(key == null ? '' : key).split('+');
    var main = parts.pop();
    if (main === '' && parts.length) main = ' ';
    var mods = { ctrl: false, shift: false, alt: false, meta: false };
    for (var i = 0; i < parts.length; i++) {
      var p = parts[i].trim().toLowerCase();
      if (p === 'ctrl' || p === 'control') mods.ctrl = true;
      else if (p === 'shift') mods.shift = true;
      else if (p === 'alt' || p === 'option') mods.alt = true;
      else if (p === 'meta' || p === 'cmd' || p === 'command') mods.meta = true;
    }
    var named = {
      enter: ['Enter', 'Enter', 13], tab: ['Tab', 'Tab', 9], escape: ['Escape', 'Escape', 27],
      esc: ['Escape', 'Escape', 27], backspace: ['Backspace', 'Backspace', 8], delete: ['Delete', 'Delete', 46],
      del: ['Delete', 'Delete', 46], space: [' ', 'Space', 32], arrowup: ['ArrowUp', 'ArrowUp', 38],
      up: ['ArrowUp', 'ArrowUp', 38], arrowdown: ['ArrowDown', 'ArrowDown', 40], down: ['ArrowDown', 'ArrowDown', 40],
      arrowleft: ['ArrowLeft', 'ArrowLeft', 37], left: ['ArrowLeft', 'ArrowLeft', 37],
      arrowright: ['ArrowRight', 'ArrowRight', 39], right: ['ArrowRight', 'ArrowRight', 39],
      home: ['Home', 'Home', 36], end: ['End', 'End', 35], pageup: ['PageUp', 'PageUp', 33],
      pagedown: ['PageDown', 'PageDown', 34], shift: ['Shift', 'ShiftLeft', 16], control: ['Control', 'ControlLeft', 17],
      alt: ['Alt', 'AltLeft', 18], meta: ['Meta', 'MetaLeft', 91]
    };
    var low = main.toLowerCase();
    if (Object.prototype.hasOwnProperty.call(named, low)) {
      var n = named[low];
      return { key: n[0], code: n[1], keyCode: n[2], mods: mods };
    }
    if (main.length === 1) {
      var upper = main.toUpperCase();
      var code = /[a-z]/i.test(main) ? 'Key' + upper : (/[0-9]/.test(main) ? 'Digit' + main : '');
      var outKey = mods.shift && /[a-z]/i.test(main) ? upper : main;
      return { key: outKey, code: code, keyCode: upper.charCodeAt(0), mods: mods };
    }
    return { key: main, code: main, keyCode: 0, mods: mods };
  }

  function focusables() {
    var list = collectDeep('a[href],button,input,textarea,select,summary,[tabindex],[contenteditable="true"]');
    var out = [];
    for (var i = 0; i < list.length; i++) {
      var e = list[i];
      if (e.disabled) continue;
      var tabindex = e.getAttribute('tabindex');
      if (tabindex === '-1') continue;
      if (!isVisible(e)) continue;
      out.push(e);
    }
    return out;
  }

  function focusNext(from, backwards) {
    var els = focusables();
    if (!els.length) return false;
    var i = els.indexOf(from);
    if (i < 0) i = els.indexOf(activeDeep());
    var nextIndex = i < 0 ? (backwards ? els.length - 1 : 0) : (i + (backwards ? -1 : 1) + els.length) % els.length;
    focusEl(els[nextIndex]);
    return true;
  }

  function deleteBackward(el) {
    if (!isEditable(el)) return false;
    if (el.isContentEditable) {
      try { if (document.execCommand('delete', false)) return true; } catch (_) {}
      var t = el.textContent || '';
      el.textContent = t.slice(0, -1);
      fireInput(el, null);
      return true;
    }
    var cur = String(el.value || '');
    var start = null;
    var end = null;
    try { start = el.selectionStart; end = el.selectionEnd; } catch (_) {}
    var next;
    if (typeof start === 'number' && typeof end === 'number') {
      if (start !== end) next = cur.slice(0, start) + cur.slice(end);
      else if (start > 0) { next = cur.slice(0, start - 1) + cur.slice(start); start = start - 1; }
      else next = cur;
      setNativeValue(el, next, false);
      try { el.setSelectionRange(start, start); } catch (_) {}
    } else {
      setNativeValue(el, cur.slice(0, -1), false);
    }
    return true;
  }

  function pressKeyOn(el, keySpec) {
    var info = parseKey(keySpec);
    var targetEl = el || activeDeep() || document.body || document.documentElement;
    if (!targetEl) return 'No focused element to receive key';
    if (targetEl !== document.body && targetEl !== document.documentElement) focusEl(targetEl);
    var editable = isEditable(targetEl) ? targetEl : (targetEl.isContentEditable ? targetEl : null);
    var init = {
      key: info.key, code: info.code, keyCode: info.keyCode, which: info.keyCode,
      bubbles: true, cancelable: true, composed: true, view: window,
      ctrlKey: info.mods.ctrl, shiftKey: info.mods.shift, altKey: info.mods.alt, metaKey: info.mods.meta
    };
    var down = new KeyboardEvent('keydown', init);
    var notPrevented = targetEl.dispatchEvent(down) && !down.defaultPrevented;
    if (!notPrevented) {
      targetEl.dispatchEvent(new KeyboardEvent('keyup', init));
      return 'Sent ' + keySpec + ' to ' + describeEl(targetEl);
    }

    var tag = (targetEl.tagName || '').toLowerCase();
    var key = info.key;
    var low = key.toLowerCase();

    if (info.mods.ctrl || info.mods.meta) {
      if (low === 'a' && editable) {
        if (tag === 'input' || tag === 'textarea') { try { targetEl.select(); } catch (_) {} }
        else {
          try {
            var range = document.createRange();
            range.selectNodeContents(targetEl);
            var sel = window.getSelection();
            sel.removeAllRanges();
            sel.addRange(range);
          } catch (_) {}
        }
      }
      targetEl.dispatchEvent(new KeyboardEvent('keyup', init));
      return 'Pressed ' + keySpec + ' on ' + describeEl(targetEl);
    }

    if (key === 'Tab') {
      focusNext(targetEl, info.mods.shift);
    } else if (key === 'Enter') {
      if (tag === 'textarea' || targetEl.isContentEditable) {
        if (editable) insertTextInto(targetEl, '\n');
      } else if (tag === 'input') {
        var form = targetEl.form;
        if (form) {
          var submit = null;
          try {
            submit = form.querySelector('button:not([type]),button[type="submit"],input[type="submit"],input[type="image"]');
          } catch (_) {}
          if (submit) submit.click();
          else if (typeof form.requestSubmit === 'function') form.requestSubmit();
        } else {
          targetEl.dispatchEvent(new KeyboardEvent('keyup', init));
          return 'Pressed Enter on ' + describeEl(targetEl);
        }
      } else if (tag === 'a' || tag === 'button' || tag === 'summary' || targetEl.getAttribute('role') === 'button' || targetEl.getAttribute('role') === 'link') {
        try { targetEl.click(); } catch (_) {}
      }
    } else if (key === ' ') {
      if (tag === 'input' && /^(checkbox|radio|submit|button|reset)$/i.test(targetEl.getAttribute('type') || '')) {
        try { targetEl.click(); } catch (_) {}
      } else if (tag === 'button' || tag === 'a' || tag === 'summary' || targetEl.getAttribute('role') === 'button') {
        try { targetEl.click(); } catch (_) {}
      } else if (editable) {
        insertTextInto(targetEl, ' ');
      }
    } else if (key === 'Backspace') {
      deleteBackward(targetEl);
    } else if (key.length === 1) {
      if (editable) insertTextInto(targetEl, key);
    } else if (key === 'ArrowUp' || key === 'ArrowDown') {
      if (targetEl === document.body || targetEl === document.documentElement) {
        window.scrollBy(0, key === 'ArrowDown' ? 120 : -120);
      } else if (tag === 'select') {
        try {
          var idx = targetEl.selectedIndex + (key === 'ArrowDown' ? 1 : -1);
          if (idx >= 0 && idx < targetEl.options.length) {
            targetEl.selectedIndex = idx;
            fireInput(targetEl, null);
            fireChange(targetEl);
          }
        } catch (_) {}
      }
    } else if (key === 'Home' || key === 'End') {
      if (editable && (tag === 'input' || tag === 'textarea')) {
        try {
          var pos = key === 'Home' ? 0 : String(targetEl.value || '').length;
          targetEl.setSelectionRange(pos, pos);
        } catch (_) {}
      } else if (targetEl === document.body || targetEl === document.documentElement) {
        window.scrollTo(0, key === 'Home' ? 0 : (document.documentElement ? document.documentElement.scrollHeight : 0));
      }
    }

    targetEl.dispatchEvent(new KeyboardEvent('keyup', init));
    return 'Pressed ' + keySpec + ' on ' + describeEl(targetEl);
  }

  function describeEl(el) {
    if (!el || !el.tagName) return 'element';
    var ref = el.getAttribute && el.getAttribute(REF_ATTR);
    var role = roleFor(el);
    var name = labelFor(el);
    return (ref ? '[ref=' + ref + '] ' : '') + role + (name ? ' "' + name.slice(0, 40) + '"' : '');
  }

  /* ------------------------------------------------------------------ */
  /* Actions                                                             */
  /* ------------------------------------------------------------------ */
  function dispatchPointer(el, c, button, down) {
    var buttons = down ? (button === 2 ? 2 : 1) : 0;
    var base = { bubbles: true, cancelable: true, composed: true, view: window, clientX: c.x, clientY: c.y, button: button, buttons: buttons };
    var type = down ? 'pointerdown' : 'pointerup';
    try {
      el.dispatchEvent(new PointerEvent(type, Object.assign({ pointerId: 1, pointerType: 'mouse', isPrimary: true }, base)));
    } catch (_) {}
    el.dispatchEvent(new MouseEvent(down ? 'mousedown' : 'mouseup', base));
  }

  function doClick(o) {
    var target = resolveTarget({ ref: o.ref, selector: o.selector, label: o.label });
    if (!target.el) return fail(target.error || 'No target element provided for click. Pass ref_id, selector, or target_text.');
    var el = target.el;
    var c = centerOf(el);
    var right = String(o.button || 'left').toLowerCase() === 'right';
    var dbl = o.double === true || o.double === 'true';
    moveCursor(c.x, c.y, right ? 'Right click' : (dbl ? 'Double click' : 'Click'));
    ripple(c.x, c.y, right);
    popArrow();
    hideBubble();
    var button = right ? 2 : 0;
    try {
      el.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, composed: true, pointerId: 1, pointerType: 'mouse', isPrimary: true, clientX: c.x, clientY: c.y }));
      el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, composed: true, view: window, clientX: c.x, clientY: c.y }));
      el.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, composed: true, view: window, clientX: c.x, clientY: c.y }));
    } catch (_) {}
    focusEl(el);
    if (right) {
      dispatchPointer(el, c, 2, true);
      dispatchPointer(el, c, 2, false);
      try { el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, composed: true, view: window, clientX: c.x, clientY: c.y, button: 2 })); } catch (_) {}
      return actionResult('Right-clicked ' + describeEl(el));
    }
    if (dbl) {
      dispatchPointer(el, c, 0, true);
      dispatchPointer(el, c, 0, false);
      dispatchPointer(el, c, 0, true);
      dispatchPointer(el, c, 0, false);
      try {
        el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, composed: true, view: window, clientX: c.x, clientY: c.y, detail: 1 }));
        el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, composed: true, view: window, clientX: c.x, clientY: c.y, detail: 2 }));
        el.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, composed: true, view: window, clientX: c.x, clientY: c.y, detail: 2 }));
      } catch (_) {}
      return actionResult('Double-clicked ' + describeEl(el));
    }
    dispatchPointer(el, c, 0, true);
    dispatchPointer(el, c, 0, false);
    try {
      if (typeof el.click === 'function') el.click();
      else el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, composed: true, view: window, clientX: c.x, clientY: c.y, detail: 1 }));
    } catch (err) {
      return fail('Click failed: ' + err);
    }
    return actionResult('Clicked ' + describeEl(el));
  }

  function doHover(o) {
    var target = resolveTarget({ ref: o.ref, selector: o.selector, label: o.label });
    if (!target.el) return fail(target.error || 'No target element provided for hover.');
    var el = target.el;
    var c = centerOf(el);
    moveCursor(c.x, c.y, 'Hover');
    hideBubble();
    try {
      el.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, composed: true, pointerId: 1, pointerType: 'mouse', isPrimary: true, clientX: c.x, clientY: c.y }));
      el.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, composed: true, view: window, clientX: c.x, clientY: c.y }));
      el.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, composed: true, view: window, clientX: c.x, clientY: c.y }));
    } catch (_) {}
    return actionResult('Hovered ' + describeEl(el));
  }

  function doType(o) {
    var target = resolveTarget({ ref: o.ref, selector: o.selector, label: o.label });
    var el = target.el;
    if (!el) {
      var act = activeDeep();
      if (isEditable(act)) el = act;
    }
    if (!el) return fail(target.error || 'No input target provided for type. Pass ref_id, selector, or target_text (from wiggle_browser_inspect).');
    if (!isEditable(el)) return fail('Target ' + describeEl(el) + ' is not an editable text field.');
    var c = centerOf(el);
    var text = o.text == null ? '' : String(o.text);
    var clear = o.clear !== false && o.clear !== 'false';
    moveCursor(c.x, c.y, text.length > 24 ? 'Typing ' + text.length + ' chars' : 'Typing');
    ripple(c.x, c.y, false);
    popArrow();
    focusEl(el);
    try {
      if (el.isContentEditable) {
        if (clear) {
          var range = document.createRange();
          range.selectNodeContents(el);
          var sel = window.getSelection();
          sel.removeAllRanges();
          sel.addRange(range);
          try { document.execCommand('delete', false); } catch (_) { el.textContent = ''; }
          fireInput(el, text);
        }
        if (text) {
          var inserted = false;
          try { inserted = document.execCommand('insertText', false, text); } catch (_) { inserted = false; }
          if (!inserted) {
            el.textContent = (el.textContent || '') + text;
            fireInput(el, text);
          }
        }
      } else {
        var prev = clear ? '' : String(el.value == null ? '' : el.value);
        setNativeValue(el, prev + text, true);
      }
    } catch (err) {
      return fail('Typing failed: ' + err);
    }
    showBubble((clear ? '' : '…') + text + (o.submit ? ' ⏎' : ''));
    var note = 'Typed ' + text.length + ' chars into ' + describeEl(el);
    if (o.submit === true || o.submit === 'true') {
      note += '. ' + pressKeyOn(el, 'Enter');
    }
    return actionResult(note);
  }

  function doPress(o) {
    var key = o.key == null ? '' : String(o.key);
    if (!key) return fail('key is required for press (for example "Enter", "Tab", "Control+A").');
    var target = resolveTarget({ ref: o.ref, selector: o.selector, label: o.label });
    var el = target.el || null;
    if (el) {
      var c = centerOf(el);
      moveCursor(c.x, c.y, 'Key ' + key);
      ripple(c.x, c.y, false);
      popArrow();
    } else {
      focusEl(null);
      moveCursor(Math.round((window.innerWidth || 800) / 2), Math.round((window.innerHeight || 600) * 0.62), 'Key ' + key);
    }
    showBubble('⌨ ' + key);
    var msg = pressKeyOn(el, key);
    return actionResult(msg);
  }

  function doSelect(o) {
    var target = resolveTarget({ ref: o.ref, selector: o.selector, label: o.label });
    if (!target.el) return fail(target.error || 'No target provided for select.');
    var el = target.el;
    if ((el.tagName || '').toLowerCase() !== 'select') {
      return fail('Target ' + describeEl(el) + ' is not a native <select>. For custom dropdowns, click the control, inspect, then click the option ref.');
    }
    var options = Array.prototype.slice.call(el.options || []);
    var chosen = null;
    if (o.value !== undefined && o.value !== null && String(o.value) !== '') {
      chosen = options.filter(function (op) { return op.value === String(o.value); })[0] || null;
    }
    if (!chosen && o.option_label) {
      var needle = clean(o.option_label).toLowerCase();
      chosen = options.filter(function (op) { return clean(op.textContent).toLowerCase() === needle; })[0] ||
        options.filter(function (op) { return clean(op.textContent).toLowerCase().indexOf(needle) >= 0; })[0] || null;
    }
    if (!chosen && (o.option_index !== undefined && o.option_index !== null && o.option_index !== '')) {
      var idx = parseInt(o.option_index, 10);
      if (!isNaN(idx) && options[idx]) chosen = options[idx];
    }
    if (!chosen && (o.option_text || o.option)) {
      var needle2 = clean(o.option_text || o.option).toLowerCase();
      chosen = options.filter(function (op) { return clean(op.textContent).toLowerCase().indexOf(needle2) >= 0; })[0] || null;
    }
    if (!chosen) {
      return fail('No option matched in ' + describeEl(el) + '. Available options: ' + options.map(function (op, i) { return i + '=' + clean(op.textContent).slice(0, 30); }).join(', ').slice(0, 300));
    }
    var c = centerOf(el);
    moveCursor(c.x, c.y, 'Select "' + clean(chosen.textContent).slice(0, 24) + '"');
    ripple(c.x, c.y, false);
    popArrow();
    try {
      el.value = chosen.value;
      el.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
      el.dispatchEvent(new Event('change', { bubbles: true, composed: true }));
      chosen.selected = true;
    } catch (err) {
      return fail('Select failed: ' + err);
    }
    return actionResult('Selected option "' + clean(chosen.textContent).slice(0, 40) + '" in ' + describeEl(el));
  }

  function doScroll(o) {
    var dir = String(o.direction || 'down').toLowerCase();
    var amount = parseInt(o.amount, 10);
    if (!amount || isNaN(amount)) amount = Math.round((window.innerHeight || 700) * 0.75);
    amount = Math.min(Math.max(amount, 20), 20000);
    var target = resolveTarget({ ref: o.ref, selector: o.selector, label: o.label });
    var cx, cy;
    if (target.el) {
      var c = centerOf(target.el);
      cx = c.x;
      cy = c.y;
      moveCursor(cx, cy, 'Scroll ' + dir);
      ripple(cx, cy, false);
      var scrollable = target.el.scrollHeight > target.el.clientHeight + 4;
      if (scrollable && !o.window) {
        var delta = (dir === 'up' ? -1 : 1) * amount;
        target.el.scrollBy({ top: delta, behavior: 'instant' });
      } else {
        target.el.scrollIntoView({ block: 'center', behavior: 'instant' });
      }
    } else {
      cx = Math.round((window.innerWidth || 800) / 2);
      cy = Math.round((window.innerHeight || 600) * (dir === 'up' || dir === 'top' ? 0.4 : 0.62));
      moveCursor(cx, cy, 'Scroll ' + dir);
      ripple(cx, cy, false);
      if (dir === 'top') window.scrollTo(0, 0);
      else if (dir === 'bottom') window.scrollTo(0, document.documentElement ? document.documentElement.scrollHeight : 0);
      else if (dir === 'up') window.scrollBy(0, -amount);
      else if (dir === 'down') window.scrollBy(0, amount);
      else if (dir === 'left') window.scrollBy(-amount, 0);
      else if (dir === 'right') window.scrollBy(amount, 0);
      else return fail('Unknown scroll direction "' + dir + '". Use up, down, left, right, top, or bottom.');
    }
    showBubble('↕ scroll ' + dir + (target.el ? ' → ' + describeEl(target.el) : ' ' + amount + 'px'));
    return actionResult('Scrolled ' + dir + (target.el ? ' to ' + describeEl(target.el) : ' by ' + amount + 'px'));
  }

  function doCheck(o, wantChecked) {
    var target = resolveTarget({ ref: o.ref, selector: o.selector, label: o.label });
    if (!target.el) return fail(target.error || 'No target provided for ' + (wantChecked ? 'check' : 'uncheck') + '.');
    var el = target.el;
    var tag = (el.tagName || '').toLowerCase();
    var type = (el.getAttribute('type') || '').toLowerCase();
    if (tag === 'input' && (type === 'checkbox' || type === 'radio')) {
      var c = centerOf(el);
      moveCursor(c.x, c.y, wantChecked ? 'Check' : 'Uncheck');
      ripple(c.x, c.y, false);
      popArrow();
      if (Boolean(el.checked) !== wantChecked && !el.disabled) el.click();
      return actionResult((wantChecked ? 'Checked ' : 'Unchecked ') + describeEl(el));
    }
    if (el.getAttribute('role') === 'checkbox' || el.getAttribute('role') === 'switch' || el.getAttribute('role') === 'radio') {
      var selected = el.getAttribute('aria-checked') === 'true';
      var c2 = centerOf(el);
      moveCursor(c2.x, c2.y, wantChecked ? 'Check' : 'Uncheck');
      ripple(c2.x, c2.y, false);
      popArrow();
      if (selected !== wantChecked) el.click();
      return actionResult((wantChecked ? 'Checked ' : 'Unchecked ') + describeEl(el));
    }
    return fail('Target ' + describeEl(el) + ' is not a checkbox, radio, or switch. Use click instead.');
  }

  function doEval(o) {
    var expression = o.expression == null ? '' : String(o.expression);
    if (!expression.trim()) return fail('expression is required for evaluate.');
    var value;
    try {
      value = (0, eval)(expression);
    } catch (err) {
      return fail('JavaScript error: ' + err);
    }
    if (value && typeof value.then === 'function') {
      return actionResult('Evaluated JavaScript (returned a Promise; not awaited)', { result: '[Promise object]' });
    }
    var out;
    if (typeof value === 'string') out = value;
    else {
      try { out = JSON.stringify(value); } catch (_) { out = String(value); }
    }
    if (out == null) out = String(value);
    if (out.length > 8000) out = out.slice(0, 8000) + '… [truncated]';
    return actionResult('Evaluated JavaScript', { result: out });
  }

  function actuate(o) {
    o = o || {};
    var kind = String(o.kind || 'click').toLowerCase();
    try {
      switch (kind) {
        case 'click': return doClick(o);
        case 'hover': return doHover(o);
        case 'type': case 'fill': return doType(o);
        case 'press': case 'key': case 'press_key': return doPress(o);
        case 'select': case 'select_option': return doSelect(o);
        case 'scroll': return doScroll(o);
        case 'check': return doCheck(o, true);
        case 'uncheck': return doCheck(o, false);
        case 'eval': case 'evaluate': return doEval(o);
        default:
          return fail('Unsupported browser action "' + kind + '". Use click, hover, type, press, select, scroll, check, uncheck, or eval.');
      }
    } catch (err) {
      return fail(String(err && err.stack ? err.stack : err));
    }
  }

  window.__wiggleAgent = {
    version: 1,
    inspect: inspect,
    snapshot: snapshot,
    actuate: actuate,
    moveTo: function (x, y, label) { moveCursor(x, y, label); return true; },
    hide: function () { if (stage) stage.classList.remove('is-on'); return true; }
  };
})();
