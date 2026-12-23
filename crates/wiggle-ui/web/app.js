import { icon, wiggleBrandLockupHtml } from './icons.js';
import { esc, renderTranscriptBlocks, renderFollowUpChips, buildConversationMarkdown, isSafeExternalUrl } from './markdown.js';
import { renderExplorerBody, renderLocalBrowserSitesHtml, renderLocalBrowserHomeHtml } from './explorer.js';
import { renderSettingsOverlay, renderSettingsNav, renderSettingsContentInner, renderModals } from './overlays.js';
import {
  prefersReducedMotion,
  spawnExitGhost,
  playEnterMorph,
  playBackdropEnter,
  recordTriggerOrigin,
  applyOriginToMenu,
  morphPillGroup,
  captureFlipGroup,
  playFlipGroup,
  staggerReveal,
  playThemeMorph,
} from './motion.js';

let currentState = null;
let localPop = { threadMenu: false, manageMenu: false, localMenu: false, effortMenu: false, bellMenu: false, accountMenu: false, homeBranchMenu: false, contextMenu: false, cmdk: false };
let sidebarCtxMenu = null; // { type: 'session'|'project', target: string|number, x, y }
let cmdkQuery = '';
let cmdkIdx = 0;
let transcriptPinnedBottom = true;
let settingsSearchQuery = '';
let sidebarSearchOpen = false;
let explorerResize = null;
let slashSelIdx = 0;
let mentionSelIdx = 0;
let lastRenameId = -1;
let skipBlurCommit = false;
let composerHistoryMode = false;
let recentToggleKey = '';
let recentToggleAt = 0;
let lastSettingsOpen = null;
let pendingHomeComposerTop = null;
let composerHintText = '';
let composerHintTimer = null;

const INLINE_SLASH_CMDS = new Set([
  '/new',
  '/clear',
  '/model',
  '/help',
  '/compact',
  '/review',
  '/undo',
  '/redo',
  '/persistent',
]);

function isInlineComposerCommand(rawText) {
  const t = String(rawText || '').trim();
  if (!t) return false;
  if (t.startsWith('!')) return true;
  if (!t.startsWith('/')) return false;
  const cmd = t.split(/\s+/)[0].toLowerCase();
  return INLINE_SLASH_CMDS.has(cmd);
}

function formatModelDisplayLabel(raw) {
  const input = String(raw || '').trim();
  if (!input) return '';
  let out = input.replace(/^(?:(?:wiggle(?:\s+engine)?|kilo|opencode)\s*[\/·]\s*)+/i, '').trim();
  // Strip at most a single leading provider/ slug (no spaces) so names like "Claude 3.7 (Thinking / Fast)" stay intact.
  out = out.replace(/^[^\s\/]+\/\s*/, '').trim();
  return out || input;
}

function isKiloModelId(rawId) {
  const norm = String(rawId || '')
    .trim()
    .replace(/^kilo\//i, '')
    .toLowerCase();
  if (!norm) return false;
  return (
    norm === 'kilo-auto/free' ||
    norm === 'openrouter/free' ||
    norm === 'reflection/beam-contributor' ||
    norm === 'stealth/glyph-cluster' ||
    norm.endsWith(':free')
  );
}

function showComposerHint(msg, ms = 3600) {
  composerHintText = String(msg || '');
  if (composerHintTimer) {
    clearTimeout(composerHintTimer);
    composerHintTimer = null;
  }
  if (composerHintText && ms > 0) {
    composerHintTimer = setTimeout(() => {
      composerHintText = '';
      composerHintTimer = null;
      if (currentState) updateComposerStatusSlot(currentState);
    }, ms);
  }
  if (currentState) updateComposerStatusSlot(currentState);
}

function prefillComposerAndFocus(text) {
  const val = String(text ?? '');
  const inp = document.getElementById('composer-input');
  if (inp) {
    inp.value = val;
    inp.focus();
    const len = val.length;
    try {
      inp.setSelectionRange(len, len);
    } catch {}
    autoResizeComposer(inp);
  }
  lastSyncedComposer = val;
  setProp('composer', val, true);
  callRust('composer_edited', [val]);
}

function willOpenNewProjectModal(rawVal) {
  if (!currentState || currentState.hasActiveProject) return false;
  // Chat mode supports standalone projectless chats — never block with "New project".
  if ((currentState.codeChatMode ?? 0) === 1) return false;
  const trimmed = String(rawVal || '').trim();
  if (!trimmed || trimmed === '/new' || trimmed === '/clear' || trimmed === '/model' || trimmed === '/help') {
    return false;
  }
  const hasItems = Array.isArray(currentState.items) && currentState.items.length > 0;
  return !hasItems;
}

function submitComposerValue(rawVal) {
  const val = String(rawVal ?? '');
  if ((currentState?.codeChatMode ?? 0) === 1 && val.trim().startsWith('!')) {
    showComposerHint('Chat mode cannot change files or run commands. Switch to Code mode.');
    return;
  }
  if (val.trim() === '!') {
    prefillComposerAndFocus('! ');
    showComposerHint('Enter a command after ! (e.g. ! git status or ! dir)');
    return;
  }
  composerHistoryMode = false;
  showComposerHint('');
  if (!isInlineComposerCommand(val) && !willOpenNewProjectModal(val)) {
    playSendTransition(val);
    document.querySelectorAll('.composer-box').forEach((b) => b.classList.add('is-glow-off'));
  }
  callRust('send_composer', [val]);
}

function playSendTransition(rawText) {
  if (isInlineComposerCommand(rawText)) return;
  const text = String(rawText || '').trim();
  const reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (reduced) return;
  const composer = document.querySelector('.composer-box');
  const home = document.querySelector('.studio-home');
  const cRect = composer ? composer.getBoundingClientRect() : null;

  // 1) Parabolic spring-arc bubble detach & drop into the chat message lane
  if (text && cRect) {
    const ta = composer.querySelector('textarea');
    const taRect = ta ? ta.getBoundingClientRect() : cRect;
    const ghost = document.createElement('div');
    ghost.className = 'send-bubble-ghost';
    ghost.textContent = text.length > 220 ? `${text.slice(0, 220)}…` : text;
    const maxW = Math.min(460, Math.max(150, cRect.width * 0.66));
    ghost.style.maxWidth = `${maxW}px`;
    ghost.style.top = `${taRect.top + 2}px`;
    ghost.style.right = `${Math.max(18, window.innerWidth - cRect.right + 14)}px`;
    document.body.appendChild(ghost);
    const chatLane = document.querySelector('.thread-transcript') || document.querySelector('.threadview');
    const laneRect = chatLane ? chatLane.getBoundingClientRect() : null;
    const targetTop = home
      ? Math.max(82, (laneRect ? laneRect.top : Math.max(82, cRect.top - 220)) + 26)
      : Math.max(74, cRect.top - 126);
    const deltaY = targetTop - (taRect.top + 2);
    const anim = ghost.animate(
      [
        {
          transform: 'translate3d(-32px, 12px, 0) scale(0.84)',
          opacity: 0.9,
          filter: 'blur(0px)',
        },
        {
          transform: `translate3d(-44px, ${deltaY * 0.48}px, 0) scale(1.06)`,
          opacity: 1,
          filter: 'blur(1px)',
          offset: 0.36,
        },
        {
          transform: `translate3d(-6px, ${deltaY * 1.03}px, 0) scale(1.015)`,
          opacity: 0.96,
          filter: 'blur(0px)',
          offset: 0.76,
        },
        {
          transform: `translate3d(0, ${deltaY}px, 0) scale(0.985)`,
          opacity: 0,
          filter: 'blur(3px)',
        },
      ],
      { duration: 660, easing: 'cubic-bezier(0.16, 1, 0.3, 1)', fill: 'forwards' }
    );
    anim.onfinish = () => ghost.remove();
  }

  // 2) Staggered optical dispersion of Home screen items + save composer top Y to glide down
  if (home && cRect) {
    pendingHomeComposerTop = cRect.top;
    const scatterTargets = Array.from(
      home.querySelectorAll('.studio-hub-clock, .studio-hub-meridiem, .studio-hub-greeting, .studio-intent-pill, .studio-recent-row')
    );
    const ghosts = [];
    scatterTargets.forEach((node, idx) => {
      const r = node.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return;
      const clone = node.cloneNode(true);
      clone.classList.add('home-scatter-ghost');
      clone.style.position = 'fixed';
      clone.style.left = `${r.left}px`;
      clone.style.top = `${r.top}px`;
      clone.style.width = `${r.width}px`;
      clone.style.height = `${r.height}px`;
      clone.style.margin = '0';
      clone.style.pointerEvents = 'none';
      clone.style.zIndex = '8500';
      ghosts.push({ clone, node, r, idx });
    });
    // Hide originals immediately after measuring rects and smoothly fade the clones out
    home.classList.add('is-scattering');
    ghosts.forEach(({ clone }) => {
      document.body.appendChild(clone);
      const a = clone.animate(
        [
          { transform: 'translate3d(0, 0, 0)', opacity: 1, filter: 'blur(0px)' },
          { transform: 'translate3d(0, -6px, 0)', opacity: 0, filter: 'blur(4px)' },
        ],
        {
          duration: 360,
          easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
          fill: 'forwards',
        }
      );
      a.onfinish = () => clone.remove();
    });
  }
}
let lastSettingsSec = -1;

const CC_WHIMSY_WORDS = [
  'Cogitating…',
  'Percolating…',
  'Combobulating…',
  'Pondering…',
  'Flibbertigibbeting…',
  'Ruminating…',
  'Caramelizing…',
  'Marinating…',
  'Simmering…',
  'Frolicking…',
  'Moseying…',
  'Moonwalking…',
  'Tinkering…',
  'Noodling…',
  'Synthesizing…',
  'Crystallizing…',
  'Weaving…',
  'Brewing…',
  'Sculpting…',
  'Untangling…',
  'Harmonizing…',
  'Daydreaming…',
  'Accomplishing…',
  'Actualizing…',
  'Baking…',
  'Beaming…',
  'Beboppin’…',
  'Befuddling…',
  'Boondoggling…',
  'Bootstrapping…',
  'Cerebrating…',
  'Channeling…',
  'Choreographing…',
  'Churning…',
  'Coalescing…',
  'Composing…',
  'Computing…',
  'Concocting…',
  'Considering…',
  'Contemplating…',
  'Cooking…',
  'Crafting…',
  'Creating…',
  'Crunching…',
  'Deciphering…',
  'Deliberating…',
  'Determining…',
  'Discombobulating…',
  'Doodling…',
  'Elucidating…',
  'Embellishing…',
  'Enchanting…',
  'Envisioning…',
  'Finagling…',
  'Finessing…',
  'Foraging…',
  'Forging…',
  'Forming…',
  'Generating…',
  'Germinating…',
  'Grooving…',
  'Hatching…',
  'Herding…',
  'Hullaballooing…',
  'Hyperspacing…',
  'Ideating…',
  'Imagining…',
  'Improvising…',
  'Incubating…',
  'Inferring…',
  'Infusing…',
  'Jitterbugging…',
  'Julienning…',
  'Kneading…',
  'Leavening…',
  'Manifesting…',
  'Meandering…',
  'Metamorphosing…',
  'Mulling…',
  'Musing…',
  'Orchestrating…',
  'Osmosing…',
  'Philosophising…',
  'Polishing…',
  'Puzzling…',
  'Reticulating…',
  'Schlepping…',
  'Shenaniganing…',
  'Shimmying…',
  'Skedaddling…',
  'Spelunking…',
  'Sprouting…',
  'Stewing…',
  'Sublimating…',
  'Swirling…',
  'Transmuting…',
  'Vibing…',
  'Wandering…',
  'Whirring…',
  'Wiggling…',
  'Wrangling…',
  'Zesting…',
];
const AI_WHIMSY_WORDS = CC_WHIMSY_WORDS;
const CC_SPARK_FRAMES = ['·', '✢', '✳', '✶', '✻', '✽', '✻', '✶', '✳', '✢'];
const CC_SPARK_STEP_MS = [138, 124, 114, 112, 120, 136, 120, 112, 114, 124];
let ccSparkIdx = 0;
let ccSparkRotDeg = 0;
let whimsyWordIdx = Math.floor(Math.random() * CC_WHIMSY_WORDS.length);
let currentWhimsyWord = CC_WHIMSY_WORDS[whimsyWordIdx];
let whimsySwapTimer = null;
let whimsyHasActiveNodes = false;

function buildCcStarburstSvgHtml() {
  return `<svg class="cc-starburst" viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
    <g class="cc-ray-a" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none">
      <line x1="12" y1="2.4" x2="12" y2="8.1" />
      <line x1="12" y1="15.9" x2="12" y2="21.6" />
      <line x1="2.4" y1="12" x2="8.1" y2="12" />
      <line x1="15.9" y1="12" x2="21.6" y2="12" />
    </g>
    <g class="cc-ray-b" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" fill="none">
      <line x1="5.2" y1="5.2" x2="9.2" y2="9.2" />
      <line x1="14.8" y1="14.8" x2="18.8" y2="18.8" />
      <line x1="18.8" y1="5.2" x2="14.8" y2="9.2" />
      <line x1="9.2" y1="14.8" x2="5.2" y2="18.8" />
    </g>
    <circle class="cc-starburst-core" cx="12" cy="12" r="2.2" fill="currentColor" />
  </svg>`;
}

function setAttrIfChanged(el, name, val) {
  if (el.getAttribute(name) !== val) el.setAttribute(name, val);
}

function applyStarburstState(el, stepIdx, rotDeg) {
  const glyph = CC_SPARK_FRAMES[stepIdx];
  const isBloom = stepIdx >= 3 && stepIdx <= 7;
  const isAlt = stepIdx % 2 === 1;
  const phase = stepIdx <= 1 || stepIdx >= 8 ? 'seed' : stepIdx <= 3 || stepIdx >= 6 ? 'flare' : 'bloom';

  if (el.classList.contains('ai-orb-spinner')) {
    el.classList.remove('ai-orb-spinner');
    el.classList.add('cc-spark-svg');
    el.innerHTML = buildCcStarburstSvgHtml();
  } else if (el.classList.contains('cc-spark-svg') && !el.querySelector('.cc-starburst')) {
    el.innerHTML = buildCcStarburstSvgHtml();
  }

  const stepStr = String(stepIdx);
  setAttrIfChanged(el, 'data-cc-step', stepStr);
  setAttrIfChanged(el, 'data-cc-glyph', glyph);
  setAttrIfChanged(el, 'data-cc-phase', phase);
  el.style.setProperty('--cc-step', stepStr);
  el.style.setProperty('--cc-rot', `${rotDeg}deg`);
  el.classList.toggle('is-bloom', isBloom);
  el.classList.toggle('is-alt', isAlt);

  const svg = el.classList.contains('cc-starburst') ? el : el.querySelector('.cc-starburst');
  if (svg) {
    if (svg !== el) {
      setAttrIfChanged(svg, 'data-cc-step', stepStr);
      setAttrIfChanged(svg, 'data-cc-glyph', glyph);
      setAttrIfChanged(svg, 'data-cc-phase', phase);
      svg.style.setProperty('--cc-step', stepStr);
      svg.style.setProperty('--cc-rot', `${rotDeg}deg`);
      svg.classList.toggle('is-bloom', isBloom);
      svg.classList.toggle('is-alt', isAlt);
    }
    const rayA = svg.querySelector('.cc-ray-a');
    const rayB = svg.querySelector('.cc-ray-b');
    if (rayA) {
      rayA.classList.toggle('is-active', !isAlt);
      rayA.classList.toggle('is-recessed', isAlt);
    }
    if (rayB) {
      rayB.classList.toggle('is-active', isAlt);
      rayB.classList.toggle('is-recessed', !isAlt);
    }
  } else if (el.classList.contains('cc-spark-spinner')) {
    if (el.textContent !== glyph) el.textContent = glyph;
  }
}

function pickNextWhimsyIdx(curr) {
  const len = CC_WHIMSY_WORDS.length;
  if (len <= 1) return 0;
  const stride = 1 + Math.floor(Math.random() * Math.min(19, len - 1));
  return (curr + stride) % len;
}

function isShimmerStatic(el) {
  return Boolean(el && el.getAttribute('data-cc-static') === '1');
}

function isWhimsyCyclingEl(el) {
  if (!el || isShimmerStatic(el)) return false;
  return (
    el.classList.contains('cc-shimmer-word') ||
    el.classList.contains('ai-whimsy-word') ||
    el.getAttribute('data-cc-whimsy') === '1'
  );
}

function getWhimsyTextForElement(el) {
  if (el && el.closest) {
    const foot = el.closest('.acts-live-foot');
    if (foot) {
      const acts = foot.closest('.acts');
      const headWhimsy = acts
        ? acts.querySelector('.acts-head-row .cc-shimmer-word:not([data-cc-static="1"]), .acts-head-row .ai-whimsy-word:not([data-cc-static="1"])')
        : null;
      if (headWhimsy && headWhimsy !== el) {
        return CC_WHIMSY_WORDS[(whimsyWordIdx + 3) % CC_WHIMSY_WORDS.length];
      }
    }
  }
  return currentWhimsyWord;
}

function applyShimmerChars(el, text) {
  if (!el) return;
  const nextText = String(text ?? '');
  if (el.dataset.ccText === nextText && el.querySelector('.cc-char')) {
    return;
  }
  const chars = Array.from(nextText);
  el.dataset.ccText = nextText;
  setAttrIfChanged(el, 'data-text', nextText);
  setAttrIfChanged(el, 'aria-label', nextText);
  el.style.setProperty('--char-count', String(Math.max(1, chars.length)));
  const frag = document.createDocumentFragment();
  for (let i = 0; i < chars.length; i++) {
    const ch = chars[i];
    const sp = document.createElement('span');
    sp.className = ch === ' ' ? 'cc-char is-space' : 'cc-char';
    sp.style.setProperty('--char-i', String(i));
    sp.setAttribute('aria-hidden', 'true');
    sp.textContent = ch;
    frag.appendChild(sp);
  }
  el.replaceChildren(frag);
}

function hydrateShimmerElement(el) {
  if (!el) return;
  if (isWhimsyCyclingEl(el)) {
    applyShimmerChars(el, getWhimsyTextForElement(el));
  } else if (el.classList.contains('cc-shimmer-word') || el.classList.contains('cc-live-action')) {
    const rawText = el.getAttribute('data-text') || el.dataset.ccText || el.textContent || '';
    applyShimmerChars(el, rawText);
  }
}

function syncLiveActivityWidgets(root = document) {
  if (!root || typeof root.querySelectorAll !== 'function') return;
  const stepIdx = prefersReducedMotion() ? 4 : ccSparkIdx;
  const rotDeg = prefersReducedMotion() ? 0 : ccSparkRotDeg;
  const syncedSvgs = new Set();
  const sparkEls = root.querySelectorAll('.cc-spark-svg, .cc-starburst, .cc-spark-spinner, .ai-orb-spinner');
  sparkEls.forEach((el) => {
    if (el.classList.contains('cc-starburst') && syncedSvgs.has(el)) return;
    applyStarburstState(el, stepIdx, rotDeg);
    if (el.classList.contains('cc-spark-svg')) {
      const innerSvg = el.querySelector('.cc-starburst');
      if (innerSvg) syncedSvgs.add(innerSvg);
    }
  });

  const shimmerEls = root.querySelectorAll('.cc-shimmer-word, .ai-whimsy-word, .cc-live-action');
  shimmerEls.forEach((el) => hydrateShimmerElement(el));

  const hasWhimsy = Boolean(
    document.querySelector('.cc-shimmer-word:not([data-cc-static="1"]), .ai-whimsy-word:not([data-cc-static="1"])')
  );
  if (!hasWhimsy && whimsyHasActiveNodes) {
    whimsyWordIdx = pickNextWhimsyIdx(whimsyWordIdx);
    currentWhimsyWord = CC_WHIMSY_WORDS[whimsyWordIdx];
    if (whimsySwapTimer) {
      clearTimeout(whimsySwapTimer);
      whimsySwapTimer = null;
    }
  }
  whimsyHasActiveNodes = hasWhimsy;
}

function scheduleCcSparkTick() {
  if (typeof window === 'undefined') return;
  const delay = prefersReducedMotion() ? 600 : (CC_SPARK_STEP_MS[ccSparkIdx] || 125);
  window.__wiggleSparkTimer = window.setTimeout(() => {
    const els = document.querySelectorAll('.cc-spark-svg, .cc-starburst, .cc-spark-spinner, .ai-orb-spinner');
    if (els.length) {
      if (prefersReducedMotion()) {
        els.forEach((el) => applyStarburstState(el, 4, 0));
      } else {
        ccSparkIdx = (ccSparkIdx + 1) % CC_SPARK_FRAMES.length;
        ccSparkRotDeg = (ccSparkRotDeg + 18) % 360;
        const synced = new Set();
        els.forEach((el) => {
          if (el.classList.contains('cc-starburst') && synced.has(el)) return;
          applyStarburstState(el, ccSparkIdx, ccSparkRotDeg);
          if (el.classList.contains('cc-spark-svg')) {
            const innerSvg = el.querySelector('.cc-starburst');
            if (innerSvg) synced.add(innerSvg);
          }
        });
      }
    }
    scheduleCcSparkTick();
  }, delay);
}

if (typeof window !== 'undefined' && !window.__wiggleSparkTimer) {
  scheduleCcSparkTick();
}

if (typeof window !== 'undefined' && !window.__wiggleWhimsyTimer) {
  window.__wiggleWhimsyTimer = window.setInterval(() => {
    const els = document.querySelectorAll('.cc-shimmer-word:not([data-cc-static="1"]), .ai-whimsy-word:not([data-cc-static="1"])');
    if (!els.length) return;
    const nextIdx = pickNextWhimsyIdx(whimsyWordIdx);
    const nextWord = CC_WHIMSY_WORDS[nextIdx];
    if (prefersReducedMotion()) {
      whimsyWordIdx = nextIdx;
      currentWhimsyWord = nextWord;
      els.forEach((el) => applyShimmerChars(el, getWhimsyTextForElement(el)));
      return;
    }
    els.forEach((el) => el.classList.add('is-swapping'));
    if (whimsySwapTimer) clearTimeout(whimsySwapTimer);
    whimsySwapTimer = window.setTimeout(() => {
      whimsySwapTimer = null;
      whimsyWordIdx = nextIdx;
      currentWhimsyWord = nextWord;
      const liveEls = document.querySelectorAll('.cc-shimmer-word:not([data-cc-static="1"]), .ai-whimsy-word:not([data-cc-static="1"])');
      liveEls.forEach((el) => {
        applyShimmerChars(el, getWhimsyTextForElement(el));
        el.classList.remove('is-swapping');
      });
    }, 210);
  }, 2600);
}
let lastRightTab = -1;
let lastSessionId = -1;
let lastIsHome = null;
let lastTranscriptSessionId = -1;
let lastTranscriptItemCount = 0;
let programmaticScrollUntil = 0;
let isPatchingDom = false;
let lastWindowControlAt = 0;
let lastSyncedComposer = '';
let prevModalKey = '';
let prevThemeLight = null;
let suppressNativeUntil = 0;
const prevPopMap = new Map();
let lastArtifactsRaw = '';
let cachedChatArtifacts = [];
let lastSourcesRaw = '';
let cachedChatSources = [];
const localBrowser = {
  url: '',
  input: '',
  mobile: false,
  lastRectKey: '',
  lastRustUrl: '',
  artifactViewMode: 'preview',
  inlineArtifacts: [],
  selectedInlineId: '',
};

function syncNativeBrowserBounds(s) {
  const anyPop = Object.values(localPop).some(Boolean);
  const hasModal = Boolean(
    !s ||
    s.settingsOpen ||
    s.projectPickerOpen ||
    s.helpModalOpen ||
    s.modelPickerOpen ||
    s.deleteConfirmOpen ||
    s.newProjectOpen ||
    s.updateModalOpen ||
    s.attachmentPreviewOpen ||
    s.permissionPending
  );
  const overlayFading = Date.now() < suppressNativeUntil;
  const stage = document.getElementById('local-browser-stage');
  let payload = { visible: false, x: 0, y: 0, w: 0, h: 0 };
  if (!window.__wiggleSplashActive && !overlayFading && s && s.auxOpen && s.rightTab === 0 && !hasModal && !anyPop && localBrowser.url && stage) {
    const r = stage.getBoundingClientRect();
    const rightPanel = document.getElementById('right-explorer-el');
    const panelRect = rightPanel ? rightPanel.getBoundingClientRect() : r;
    const minLeft = Math.ceil(panelRect.left) + 1;
    const maxRight = Math.floor(panelRect.right) - 1;
    const maxBottom = Math.floor(panelRect.bottom) - 1;

    let x = Math.max(minLeft, Math.ceil(r.left));
    let right = Math.min(maxRight, Math.floor(r.right));
    let w = Math.max(0, right - x);
    if (localBrowser.mobile && w > 422) {
      x = Math.round(x + (w - 390) / 2);
      w = 390;
    }
    const y = Math.ceil(r.top) + (localBrowser.mobile ? 16 : 0);
    const bottom = Math.min(maxBottom, Math.floor(r.bottom) - (localBrowser.mobile ? 16 : 0));
    const h = Math.max(0, bottom - y);
    if (w >= 24 && h >= 24) {
      payload = {
        visible: true,
        x,
        y,
        w,
        h,
      };
    }
  }
  const key = `${payload.visible ? 1 : 0}:${payload.x}:${payload.y}:${payload.w}:${payload.h}`;
  if (key !== localBrowser.lastRectKey) {
    localBrowser.lastRectKey = key;
    callRust('browser_sync_rect', [JSON.stringify(payload)]);
  }
}

let browserStageObserver = null;
function ensureBrowserStageObserver() {
  const stage = document.getElementById('local-browser-stage');
  if (!stage || stage._lbObserved || typeof ResizeObserver === 'undefined') return;
  stage._lbObserved = true;
  if (!browserStageObserver) {
    browserStageObserver = new ResizeObserver(() => {
      if (currentState) syncNativeBrowserBounds(currentState);
    });
  }
  browserStageObserver.observe(stage);
}

function normalizeLocalBrowserUrl(raw) {
  const v = (raw || '').trim();
  if (!v) return '';
  if (/^https?:\/\//i.test(v)) return v;
  if (!/\s/.test(v)) {
    if (/^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?(\/.*)?$/i.test(v)) return `http://${v}`;
    if (/^\d{1,3}(\.\d{1,3}){3}(:\d+)?(\/.*)?$/.test(v)) return `http://${v}`;
    if (/^[\w-]+(\.[\w-]+)+(\/.*)?$/i.test(v)) return `https://${v}`;
  }
  return `https://www.google.com/search?q=${encodeURIComponent(v)}`;
}

function navigateLocalBrowser(raw) {
  const url = normalizeLocalBrowserUrl(raw);
  if (!url) {
    localBrowser.url = '';
    localBrowser.input = '';
    callRust('browser_navigate', ['']);
    if (currentState) syncLocalBrowserDom(currentState);
    return;
  }
  localBrowser.url = url;
  localBrowser.input = url;
  localDrafts['local-browser-url'] = url;
  callRust('browser_navigate', [url]);
  if (currentState) syncLocalBrowserDom(currentState);
}

function syncLocalBrowserDom(s) {
  const shell = document.getElementById('local-browser-shell');
  if (!shell) {
    syncNativeBrowserBounds(s);
    return;
  }
  const backBtn = document.getElementById('lb-back-btn');
  const fwdBtn = document.getElementById('lb-fwd-btn');
  const reloadBtn = document.getElementById('lb-reload-btn');
  const devtoolsBtn = document.getElementById('lb-devtools-btn');
  const extBtn = document.getElementById('lb-ext-btn');
  const mobileBtn = document.getElementById('lb-mobile-btn');
  const addrInp = document.getElementById('local-browser-url');
  const sitesBar = document.getElementById('local-browser-sites');
  const stage = document.getElementById('local-browser-stage');

  if (backBtn) backBtn.disabled = !localBrowser.url;
  if (fwdBtn) fwdBtn.disabled = !localBrowser.url;
  if (reloadBtn) reloadBtn.disabled = !localBrowser.url;
  if (devtoolsBtn) devtoolsBtn.disabled = !localBrowser.url;
  if (extBtn) extBtn.disabled = !localBrowser.url;
  if (mobileBtn) mobileBtn.setAttribute('aria-pressed', localBrowser.mobile ? 'true' : 'false');
  if (addrInp && addrInp !== document.activeElement) {
    const targetVal = localBrowser.input !== undefined ? localBrowser.input : localBrowser.url;
    if (addrInp.value !== targetVal) addrInp.value = targetVal;
  }
  if (sitesBar) {
    const sitesHtml = renderLocalBrowserSitesHtml(s, localBrowser);
    sitesBar.style.display = sitesHtml ? '' : 'none';
    patchRegion('local-browser-sites', sitesHtml);
  }
  if (stage) {
    stage.classList.toggle('is-mobile', Boolean(localBrowser.mobile));
    if (localBrowser.url) {
      if (!document.getElementById('local-browser-native-host')) {
        stage.innerHTML = `<div id="local-browser-native-host" style="flex:1;display:flex;align-items:center;justify-content:center;color:var(--faint);font-size:var(--font-size-ui)">Loading ${esc(localBrowser.url)}...</div>`;
      }
    } else {
      patchRegion('local-browser-stage', renderLocalBrowserHomeHtml(s));
    }
    ensureBrowserStageObserver();
  }
  requestAnimationFrame(() => syncNativeBrowserBounds(currentState || s));
}

function scrollTranscriptToBottom(smooth = false) {
  transcriptPinnedBottom = true;
  programmaticScrollUntil = Date.now() + (smooth ? 420 : 120);
  requestAnimationFrame(() => {
    const el = document.getElementById('transcript-messages');
    if (!el) return;
    if (smooth && typeof el.scrollTo === 'function') {
      el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' });
    } else {
      el.scrollTop = el.scrollHeight;
    }
  });
}

function triggerAnim(el, cls, ms = 620) {
  if (!el) return;
  if (el._animTimer) clearTimeout(el._animTimer);
  el.classList.remove(cls);
  void el.offsetWidth;
  el.classList.add(cls);
  el._animTimer = setTimeout(() => {
    el.classList.remove(cls);
    el._animTimer = null;
  }, ms);
}
const localDrafts = {};
const shellCmdHistory = [];
let shellCmdIdx = 0;

function closeMenus() {
  localPop = { threadMenu: false, manageMenu: false, localMenu: false, effortMenu: false, bellMenu: false, accountMenu: false, homeBranchMenu: false, contextMenu: false, cmdk: false };
}

function ctxSession(target) {
  const id = Number(target);
  const list = (currentState?.sessions || []).concat(currentState?.archivedSessions || []);
  return list.find((x) => Number(x.id) === id) || null;
}
function ctxProjectPinned(target) {
  const p = (currentState?.projects || []).find((x) => x.path === target);
  if (p) return !!p.pinned;
  return (currentState?.settings?.pinnedProjects || []).some((x) => x === target);
}
function ctxProjectExpanded(target) {
  const p = (currentState?.projects || []).find((x) => x.path === target);
  return p ? !!p.expanded : true;
}

function buildCtxMenuHtml(type, target) {
  const item = (action, ico, label, key, danger = false) =>
    `<button type="button" class="ctx-item${danger ? ' danger' : ''}" data-ctx-action="${action}" data-ctx-key="${key || ''}">${icon(ico)}<span class="ctx-label">${label}</span>${key ? `<span class="ctx-key">${key}</span>` : ''}</button>`;
  if (type === 'session') {
    const sess = ctxSession(target);
    const pinned = !!sess?.pinned;
    const archived = !!sess?.archived;
    return [
      item('settle', 'check', 'Settle', 'E'),
      item('pin', 'pin', pinned ? 'Unpin' : 'Pin', 'P'),
      item('rename', 'pencil', 'Rename', 'R'),
      item('markUnread', 'messageSquare', 'Mark unread', 'X'),
      item('archive', 'archive', archived ? 'Unarchive' : 'Archive', 'A'),
      '<div class="ctx-sep"></div>',
      item('delete', 'trash2', 'Delete', 'D', true),
    ].join('');
  }
  const pinned = ctxProjectPinned(target);
  const expanded = ctxProjectExpanded(target);
  return [
    item('newThread', 'plus', 'New thread', 'N'),
    item('pinProject', 'pin', pinned ? 'Unpin project' : 'Pin project', 'P'),
    item('renameProject', 'pencil', 'Rename project', 'R'),
    item('reveal', 'folderOpen', 'Reveal folder', 'O'),
    item('copyPath', 'copy', 'Copy path', 'C'),
    item('collapse', 'chevronDown', expanded ? 'Collapse' : 'Expand', 'L'),
    '<div class="ctx-sep"></div>',
    item('deleteProject', 'trash2', 'Delete project', 'D', true),
  ].join('');
}

function openSidebarCtxMenu(type, target, x, y) {
  closeSidebarCtxMenu();
  sidebarCtxMenu = { type, target, x, y };
  const el = document.createElement('div');
  el.id = 'sidebar-ctx-menu';
  el.className = 'ctx-menu';
  el.innerHTML = buildCtxMenuHtml(type, target);
  document.body.appendChild(el);
  const rect = el.getBoundingClientRect();
  let left = x, top = y;
  if (left + rect.width > window.innerWidth - 8) left = window.innerWidth - rect.width - 8;
  if (top + rect.height > window.innerHeight - 8) top = window.innerHeight - rect.height - 8;
  el.style.left = Math.max(8, left) + 'px';
  el.style.top = Math.max(8, top) + 'px';
  el.tabIndex = -1;
  el.focus();
  el.querySelectorAll('[data-ctx-action]').forEach((btn) => {
    btn.addEventListener('click', (ev) => {
      ev.stopPropagation();
      handleCtxAction(type, target, btn.getAttribute('data-ctx-action'));
      closeSidebarCtxMenu();
    });
  });
  document.addEventListener('keydown', ctxKeydown, true);
}

function closeSidebarCtxMenu() {
  sidebarCtxMenu = null;
  const el = document.getElementById('sidebar-ctx-menu');
  if (el) el.remove();
  document.removeEventListener('keydown', ctxKeydown, true);
}

function handleCtxAction(type, target, action) {
  if (type === 'session') {
    const id = Number(target);
    switch (action) {
      case 'settle': callRust('mark_session_read', [id]); break;
      case 'pin': callRust('toggle_pin_session', [id]); break;
      case 'rename': callRust('begin_rename', [id]); break;
      case 'markUnread': callRust('mark_session_unread', [id]); break;
      case 'archive': callRust('toggle_archive_session', [id]); break;
      case 'delete': openDeleteConfirm('session', id); break;
    }
  } else {
    const path = String(target);
    switch (action) {
      case 'newThread': callRust('new_chat_in_project', [path]); break;
      case 'pinProject': callRust('toggle_pin_project', [path]); break;
      case 'renameProject': {
        const name = window.prompt('Rename project', (path.split(/[\\/]/).pop() || ''));
        if (name && name.trim()) callRust('rename_project', [path, name.trim()]);
        break;
      }
      case 'reveal': callRust('open_in_explorer', [path]); break;
      case 'copyPath': if (navigator.clipboard) navigator.clipboard.writeText(path); break;
      case 'collapse': callRust('toggle_project_expand', [path]); break;
      case 'deleteProject': openDeleteConfirm('project', path); break;
    }
  }
}

function ctxKeydown(e) {
  if (!sidebarCtxMenu) return;
  const ae = document.activeElement;
  if (ae && (ae.tagName === 'INPUT' || ae.tagName === 'TEXTAREA' || ae.isContentEditable)) return;
  if (e.key === 'Escape') { closeSidebarCtxMenu(); return; }
  const key = (e.key || '').toUpperCase();
  const btn = document.querySelector(`#sidebar-ctx-menu [data-ctx-key="${key}"]`);
  if (btn) {
    e.preventDefault();
    e.stopPropagation();
    btn.click();
  }
}

document.addEventListener('mousedown', (e) => {
  if (e.button !== 2) return;
  const thread = e.target.closest('.sidebar-thread');
  if (thread) {
    e.preventDefault();
    e.stopPropagation();
    openSidebarCtxMenu('session', thread.getAttribute('data-id'), e.clientX, e.clientY);
    return;
  }
  const proj = e.target.closest('.sidebar-project-head');
  if (proj) {
    e.preventDefault();
    e.stopPropagation();
    openSidebarCtxMenu('project', proj.getAttribute('data-path'), e.clientX, e.clientY);
  }
});

document.addEventListener('contextmenu', (e) => {
  const thread = e.target.closest('.sidebar-thread');
  const proj = e.target.closest('.sidebar-project-head');
  if (thread || proj) {
    e.preventDefault();
    e.stopPropagation();
  }
});

document.addEventListener('click', (e) => {
  if (sidebarCtxMenu && !e.target.closest('#sidebar-ctx-menu')) closeSidebarCtxMenu();
}, true);

function buildCmdkItems(s, query = '') {
  if (!s) return [];
  const isChatMode = (s.codeChatMode ?? 0) === 1;
  const items = [
    { group: 'Actions', id: 'act:new-chat', label: isChatMode ? 'New chat' : 'New chat session', ico: 'pencil', kbd: 'Ctrl+N', run: () => callRust('new_session') },
    { group: 'Actions', id: 'act:browser', label: isChatMode ? 'Open Web Preview' : 'Open Local Browser & Google Search', ico: 'globe', kbd: 'Panel', run: () => callRust('switch_right_tab', [0]) },
    ...(isChatMode
      ? [
          { group: 'Actions', id: 'act:artifacts', label: 'Open Artifacts Panel', ico: 'fileText', kbd: 'Panel', run: () => callRust('open_chat_artifact', ['']) },
          { group: 'Actions', id: 'act:export', label: 'Export chat as Markdown', ico: 'download', kbd: 'Export', run: () => callRust('export_chat_markdown') },
        ]
      : [
          { group: 'Actions', id: 'act:files', label: 'Open Workspace Files', ico: 'folder', kbd: 'Panel', run: () => callRust('switch_right_tab', [1]) },
          { group: 'Actions', id: 'act:terminal', label: 'Open Interactive Terminal', ico: 'terminal', kbd: 'Panel', run: () => callRust('switch_right_tab', [2]) },
          { group: 'Actions', id: 'act:changes', label: 'Open Git Changes & Diff', ico: 'gitBranch', kbd: 'Panel', run: () => callRust('switch_right_tab', [3]) },
        ]),
    { group: 'Actions', id: 'act:usage', label: 'Open Usage & Quota', ico: 'barChart', kbd: 'Panel', run: () => callRust('switch_right_tab', [4]) },
    { group: 'Actions', id: 'act:theme', label: s.isLight ? 'Switch to Obsidian Dark theme' : 'Switch to Porcelain Light theme', ico: s.isLight ? 'moon' : 'sun', kbd: 'Theme', run: () => callRust('select_palette', [s.isLight ? 'wiggle' : 'wiggle-light']) },
    ...(!isChatMode
      ? [{ group: 'Actions', id: 'act:project', label: 'Switch workspace folder...', ico: 'folderOpen', kbd: 'Ctrl+O', run: () => setProp('projectPickerOpen', true) }]
      : []),
    { group: 'Actions', id: 'act:compact', label: 'Compact conversation context', ico: 'sparkles', kbd: '/compact', run: () => callRust('compact_context') },
    { group: 'Actions', id: 'act:clear', label: 'Clear current conversation', ico: 'trash2', kbd: '/clear', run: () => callRust('send_composer', ['/clear']) },
    { group: 'Actions', id: 'act:settings', label: 'Open Settings', ico: 'settings', kbd: 'Prefs', run: () => setProp('settingsOpen', true) },
    { group: 'Actions', id: 'act:replay-splash', label: 'Replay startup splash screen', ico: 'sparkles', kbd: 'Intro', run: () => { if (typeof window.__wigglePlaySplash === 'function') window.__wigglePlaySplash({ replay: true }); } },
    { group: 'Actions', id: 'act:restart', label: 'Restart Wiggle Engine', ico: 'refreshCw', kbd: isChatMode ? 'Engine' : 'ACP', run: () => callRust('restart_engine') },
  ];
  for (const sess of (s.sessions || []).slice(0, 12)) {
    items.push({
      group: 'Chats',
      id: `sess:${sess.id}`,
      label: sess.name || 'Untitled session',
      sub: sess.cwd || '',
      ico: sess.running ? 'zap' : 'messageSquare',
      kbd: sess.active ? 'Active' : '',
      run: () => callRust('select_session', [sess.id]),
    });
  }
  for (const m of (s.models || []).slice(0, 20)) {
    items.push({
      group: 'Models',
      id: `model:${m.value}`,
      label: formatModelDisplayLabel(m.label || m.value),
      sub: m.description || 'Model',
      ico: 'sparkles',
      kbd: m.selected ? 'Active' : '',
      run: () => callRust('select_model', [m.value]),
    });
  }
  const q = query.trim().toLowerCase();
  if (!q) return items.slice(0, 14);
  return items.filter((it) => `${it.label} ${it.sub || ''} ${it.group}`.toLowerCase().includes(q)).slice(0, 18);
}

function renderCmdkListHtml(s) {
  const items = buildCmdkItems(s, cmdkQuery);
  if (cmdkIdx >= items.length) cmdkIdx = Math.max(0, items.length - 1);
  let lastGroup = '';
  const listHtml = items.map((it, idx) => {
    const grp = it.group !== lastGroup ? `<div class="cmdk-group-label">${esc(it.group)}</div>` : '';
    lastGroup = it.group;
    return `${grp}<button type="button" class="cmdk-item${idx === cmdkIdx ? ' is-selected' : ''}" data-action="run-cmdk" data-idx="${idx}">
      <span class="cmdk-item-ico">${icon(it.ico)}</span>
      <span class="cmdk-item-label">${esc(it.label)}</span>
      ${it.sub ? `<span class="cmdk-item-sub">${esc(it.sub)}</span>` : ''}
      ${it.kbd ? `<kbd class="wiggle-kbd cmdk-item-kbd">${esc(it.kbd)}</kbd>` : ''}
    </button>`;
  }).join('');
  return listHtml || '<div class="explorer-empty" style="padding:20px">No matching commands, chats, or models.</div>';
}

function renderCmdkModal(s) {
  if (!localPop.cmdk || !s) return '';
  return `<div class="modal-backdrop" data-action="close-modals">
    <div id="wiggle-cmdk" class="modal modal-panel cmdk-panel">
      <div class="cmdk-head">
        <span class="cmdk-search-ico">${icon('search')}</span>
        <input id="cmdk-search-input" class="cmdk-input" type="text" placeholder="Type a command, switch model, or jump to a chat..." value="${esc(cmdkQuery)}" autocomplete="off" spellcheck="false" />
        <kbd class="wiggle-kbd">Esc</kbd>
      </div>
      <div id="cmdk-list" class="cmdk-list">${renderCmdkListHtml(s)}</div>
    </div>
  </div>`;
}

export function ipc(type, payload = {}) {
  try {
    if (window.ipc && typeof window.ipc.postMessage === 'function') {
      window.ipc.postMessage(JSON.stringify({ type, ...payload }));
    }
  } catch (err) {
    console.error('ipc error', err);
  }
}

export function callRust(name, args = [], set = undefined) {
  ipc('call', { name, args, ...(set ? { set } : {}) });
}

export function setProp(prop, value, silent = false) {
  ipc('set', { prop, value, silent });
}

let pendingDeleteConfirm = { kind: '', target: '' };

function openDeleteConfirm(kind, target) {
  pendingDeleteConfirm = { kind: String(kind || ''), target: String(target ?? '') };
  setProp('deleteConfirmKind', pendingDeleteConfirm.kind);
  setProp('deleteConfirmTarget', pendingDeleteConfirm.target);
  setProp('deleteConfirmOpen', true);
}

function applyRootAttributes(s) {
  const html = document.documentElement;
  html.setAttribute('data-theme', s.isLight ? 'light' : 'dark');
  html.setAttribute('data-density', s.isCompact ? 'compact' : 'comfortable');
  html.setAttribute('data-contrast', s.isHighContrast ? 'strong' : 'default');
  html.setAttribute('data-wiggle-mode', (s.codeChatMode ?? 0) === 1 ? 'chat' : 'code');
  html.removeAttribute('data-wallpaper');
  html.removeAttribute('data-wallpaper-backdrop');
  html.removeAttribute('data-wallpaper-raw');
  html.style.removeProperty('--wallpaper-backdrop');
  html.style.removeProperty('--wallpaper-raw');
}

function captureFocus() {
  const el = document.activeElement;
  if (!el || !el.id) return null;
  if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') {
    return {
      id: el.id,
      start: el.selectionStart ?? null,
      end: el.selectionEnd ?? null,
      val: el.value,
    };
  }
  return { id: el.id };
}

function restoreFocus(snap) {
  if (!snap || !snap.id) return;
  const el = document.getElementById(snap.id);
  if (!el) return;
  el.focus({ preventScroll: true });
  if (typeof snap.start === 'number' && typeof el.setSelectionRange === 'function') {
    if (typeof snap.val === 'string' && el.value !== snap.val) {
      el.value = snap.val;
    }
    try {
      el.setSelectionRange(snap.start, snap.end ?? snap.start);
    } catch {}
  }
}

function syncFooterInPlace(existing, nextNode) {
  const nextFooter = nextNode.querySelector('.msg-footer');
  const curFooter = existing.querySelector('.msg-footer');
  if (!nextFooter) return;
  if (!curFooter) {
    existing.appendChild(nextFooter.cloneNode(true));
    return;
  }
  const curCopy = curFooter.querySelector('.msg-copy');
  const nextCopy = nextFooter.querySelector('.msg-copy');
  if (curCopy && nextCopy) {
    const nextText = nextCopy.getAttribute('data-text') || '';
    if (curCopy.getAttribute('data-text') !== nextText) {
      curCopy.setAttribute('data-text', nextText);
    }
  }
  const curFork = curFooter.querySelector('.msg-fork');
  const nextFork = nextFooter.querySelector('.msg-fork');
  if (curFork && nextFork) {
    for (const attr of ['data-msg-idx', 'data-turn', 'data-id']) {
      const v = nextFork.getAttribute(attr);
      if (v !== null && curFork.getAttribute(attr) !== v) {
        curFork.setAttribute(attr, v);
      }
    }
  }
}

function countProseChars(root) {
  if (!root) return 0;
  let total = 0;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      const p = node.parentElement;
      if (!p || p.closest('.md-code-head, .md-copy, .artifact-inline-card')) return NodeFilter.FILTER_REJECT;
      return node.nodeValue ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
    },
  });
  let n;
  while ((n = walker.nextNode())) total += Array.from(n.nodeValue).length;
  return total;
}

function getCharAtProseOffset(root, targetOffset) {
  if (!root || targetOffset < 0) return { ch: '', inCode: false };
  let seen = 0;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      const p = node.parentElement;
      if (!p || p.closest('.md-code-head, .md-copy, .artifact-inline-card')) return NodeFilter.FILTER_REJECT;
      return node.nodeValue ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
    },
  });
  let n;
  while ((n = walker.nextNode())) {
    const chars = Array.from(n.nodeValue);
    if (targetOffset < seen + chars.length) {
      return {
        ch: chars[targetOffset - seen],
        inCode: Boolean(n.parentElement && n.parentElement.closest('pre, code')),
      };
    }
    seen += chars.length;
  }
  return { ch: '', inCode: false };
}

function appendStreamTokens(seg, sliceText, now) {
  // Emit spaces/newlines as text nodes and each contiguous word as a single .stream-word span
  // so kerning and word-boundary line wrapping remain crisp while streaming.
  const parts = sliceText.split(/(\s+)/);
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (!part) continue;
    if (/^\s+$/.test(part)) {
      const last = seg.lastChild;
      if (last && last.nodeType === 3) {
        last.nodeValue += part;
      } else {
        seg.appendChild(document.createTextNode(part));
      }
    } else {
      const last = seg.lastChild;
      if (last && last.nodeType === 1 && last.classList.contains('stream-word') && (now - (last._born || 0) < 90)) {
        last.textContent += part;
      } else {
        const sp = document.createElement('span');
        sp.className = 'stream-word';
        sp._born = now;
        sp.textContent = part;
        seg.appendChild(sp);
      }
    }
  }
}

function syncStreamTextSegment(seg, targetChars, budgetObj, now) {
  const want = Math.min(targetChars.length, budgetObj.left);
  budgetObj.left -= want;
  const wantText = targetChars.slice(0, want).join('');

  if (seg._renderedText === wantText) {
    // Collapse expired .stream-word spans into plain text to keep DOM ultra-light
    const children = seg.childNodes;
    for (let i = 0; i < children.length; i++) {
      const c = children[i];
      if (c.nodeType === 1 && c.classList && (c.classList.contains('stream-word') || c.classList.contains('stream-char'))) {
        if (now - (c._born || 0) > 370) {
          const prev = c.previousSibling;
          if (prev && prev.nodeType === 3) {
            prev.nodeValue += c.textContent;
            c.remove();
            i--;
          } else {
            seg.replaceChild(document.createTextNode(c.textContent), c);
          }
        }
      }
    }
    return;
  }

  const prevChars = seg._renderedChars || [];
  const prevLen = prevChars.length;
  const prevText = seg._renderedText || '';
  if (want >= prevLen && wantText.startsWith(prevText)) {
    const delta = targetChars.slice(prevLen, want).join('');
    if (delta) appendStreamTokens(seg, delta, now);
  } else {
    let common = 0;
    const minLen = Math.min(prevLen, want);
    while (common < minLen && prevChars[common] === targetChars[common]) common++;
    if (common === 0) {
      seg.textContent = '';
      if (wantText) appendStreamTokens(seg, wantText, now);
    } else {
      if (common < prevLen) {
        seg.textContent = targetChars.slice(0, common).join('');
      }
      const delta = targetChars.slice(common, want).join('');
      if (delta) appendStreamTokens(seg, delta, now);
    }
  }
  seg._renderedText = wantText;
  seg._renderedChars = targetChars.slice(0, want);
}

function syncElementChildrenInPlace(liveEl, targetEl, budgetObj, now) {
  const targetChildren = Array.from(targetEl.childNodes);
  let liveIdx = 0;

  for (let i = 0; i < targetChildren.length; i++) {
    const tChild = targetChildren[i];
    if (tChild.nodeType === 3) {
      const chars = Array.from(tChild.nodeValue || '');
      if (chars.length === 0) continue;
      if (budgetObj.left <= 0) break;

      let seg = liveEl.childNodes[liveIdx];
      if (!seg || seg.nodeType !== 1 || !seg.classList.contains('stream-text')) {
        const nextSeg = document.createElement('span');
        nextSeg.className = 'stream-text';
        if (seg) {
          liveEl.replaceChild(nextSeg, seg);
        } else {
          liveEl.appendChild(nextSeg);
        }
        seg = nextSeg;
      }
      syncStreamTextSegment(seg, chars, budgetObj, now);
      liveIdx++;
    } else if (tChild.nodeType === 1) {
      const isStaticChrome =
        tChild.classList.contains('md-code-head') ||
        tChild.classList.contains('md-copy') ||
        tChild.classList.contains('artifact-inline-card');
      if (!isStaticChrome && budgetObj.left <= 0) break;

      let liveChild = liveEl.childNodes[liveIdx];
      const sameShape =
        liveChild &&
        liveChild.nodeType === 1 &&
        liveChild.tagName === tChild.tagName &&
        liveChild.className === tChild.className;

      if (!sameShape) {
        const cloned = isStaticChrome
          ? tChild.cloneNode(true)
          : document.createElement(tChild.tagName.toLowerCase());
        if (!isStaticChrome) {
          for (const attr of tChild.attributes) {
            cloned.setAttribute(attr.name, attr.value);
          }
        }
        if (liveChild) {
          liveEl.replaceChild(cloned, liveChild);
        } else {
          liveEl.appendChild(cloned);
        }
        liveChild = cloned;
      } else {
        for (const attr of tChild.attributes) {
          if (liveChild.getAttribute(attr.name) !== attr.value) {
            liveChild.setAttribute(attr.name, attr.value);
          }
        }
      }

      if (!isStaticChrome) {
        syncElementChildrenInPlace(liveChild, tChild, budgetObj, now);
      } else if (liveChild.innerHTML !== tChild.innerHTML) {
        liveChild.innerHTML = tChild.innerHTML;
      }
      liveIdx++;
    }
  }

  while (liveEl.childNodes.length > liveIdx) {
    liveEl.lastChild.remove();
  }
}

function ensureArticleStreamState(article) {
  if (article._streamState) return article._streamState;
  const state = {
    targetProse: null,
    totalChars: 0,
    revealedChars: 0,
    nextAt: 0,
    rafId: 0,
    finishing: false,
  };
  article._streamState = state;
  return state;
}

function stepArticleStream(article) {
  const st = article._streamState;
  if (!st || !st.targetProse) return;
  const liveProse = article.querySelector('.prose');
  if (!liveProse) {
    st.rafId = 0;
    return;
  }

  const now = performance.now();
  let advanced = false;
  let emittedThisFrame = 0;
  if (st.nextAt === 0) st.nextAt = now;

  // Advance one whole word per tick in prose so each word materializes smoothly without splitting mid-word
  let steppedWord = false;
  while (st.revealedChars < st.totalChars && now >= st.nextAt && emittedThisFrame < 36) {
    const { ch, inCode } = getCharAtProseOffset(st.targetProse, st.revealedChars);
    st.revealedChars += 1;
    emittedThisFrame += 1;
    advanced = true;

    const backlog = st.totalChars - st.revealedChars;
    const isWordEnd = ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r';
    if (!inCode && isWordEnd) {
      const delay = st.finishing
        ? (backlog > 180 ? 14 : 28)
        : (backlog > 220 ? 16 : backlog > 80 ? 28 : 42);
      st.nextAt = now + delay;
      steppedWord = true;
      break;
    }
    if (inCode && (ch === '\n' || ch === '\r' || emittedThisFrame >= 10)) {
      st.nextAt = now + (backlog > 160 ? 10 : 18);
      break;
    }
  }
  if (!steppedWord && emittedThisFrame >= 36) {
    st.nextAt = now + 12;
  }

  if (advanced || st.revealedChars >= st.totalChars) {
    syncElementChildrenInPlace(liveProse, st.targetProse, { left: st.revealedChars }, now);
  }

  // Keep ticking until queue drains and all .stream-word spans have settled
  const hasActiveTokens = Boolean(liveProse.querySelector('.stream-word, .stream-char'));
  if (st.revealedChars < st.totalChars || hasActiveTokens) {
    article.classList.toggle('is-streaming', !st.finishing || st.revealedChars < st.totalChars);
    st.rafId = requestAnimationFrame(() => stepArticleStream(article));
  } else {
    st.rafId = 0;
    article.classList.remove('is-streaming');
    if (st.finishing && st.targetProse) {
      liveProse.innerHTML = st.targetProse.innerHTML;
      article._streamState = null;
    }
  }
}

function updateStreamingArticleInPlace(existing, nextNode, isBusy) {
  syncFooterInPlace(existing, nextNode);
  const nextProse = nextNode.querySelector('.prose');
  if (!nextProse) return;

  const st = ensureArticleStreamState(existing);
  st.targetProse = nextProse;
  st.totalChars = countProseChars(nextProse);
  st.finishing = !isBusy;
  existing.classList.toggle('is-streaming', isBusy || st.revealedChars < st.totalChars);

  if (st.revealedChars > st.totalChars) {
    st.revealedChars = st.totalChars;
  }

  if (!st.rafId) {
    if (st.nextAt === 0) st.nextAt = performance.now();
    st.rafId = requestAnimationFrame(() => stepArticleStream(existing));
  }
}

function startArticleStreamFromZero(article, isBusy) {
  const liveProse = article.querySelector('.prose');
  const targetProse = liveProse ? liveProse.cloneNode(true) : null;
  if (!liveProse || !targetProse) return;
  const total = countProseChars(targetProse);
  if (total <= 0) return;
  liveProse.innerHTML = '';
  const st = ensureArticleStreamState(article);
  st.targetProse = targetProse;
  st.totalChars = total;
  st.revealedChars = 0;
  st.finishing = !isBusy;
  st.nextAt = performance.now();
  article.classList.add('is-streaming');
  st.rafId = requestAnimationFrame(() => stepArticleStream(article));
}

const subgroupOpenOverrides = new Map();

function getSessionSubgroupScope() {
  const sid = currentState?.activeId ?? 'default';
  return `s:${sid}`;
}

function getTurnKey(actsEl, fallbackIdx = 0) {
  if (!actsEl) return `t:${fallbackIdx}`;
  const explicit = actsEl.getAttribute('data-turn');
  if (explicit) return `t:${explicit}`;
  const toggle = actsEl.querySelector('[data-turn]');
  const t = toggle ? toggle.getAttribute('data-turn') : '';
  return t ? `t:${t}` : `t:idx:${fallbackIdx}`;
}

function getSubgroupKey(detailsEl, turnKey, fallbackIdx = 0) {
  if (!detailsEl) return '';
  const scope = getSessionSubgroupScope();
  const explicit = detailsEl.getAttribute('data-subgroup-key') || detailsEl.getAttribute('data-key');
  if (explicit) return `${scope}:${turnKey}:${explicit}`;
  const firstItem = detailsEl.querySelector('[data-id]');
  const firstId = firstItem ? firstItem.getAttribute('data-id') : '';
  if (firstId) return `${scope}:${turnKey}:item:${firstId}`;
  const lbl = detailsEl.querySelector('.act-subgroup-label')?.textContent?.trim() || '';
  const kindHint = lbl.replace(/\d+/g, '#');
  return `${scope}:${turnKey}:idx:${fallbackIdx}:${kindHint}`;
}

function rememberSubgroupOverride(key, isOpen) {
  if (!key) return;
  if (subgroupOpenOverrides.size > 400 && !subgroupOpenOverrides.has(key)) {
    const firstKey = subgroupOpenOverrides.keys().next().value;
    if (firstKey !== undefined) subgroupOpenOverrides.delete(firstKey);
  }
  subgroupOpenOverrides.set(key, Boolean(isOpen));
}

function setDetailsOpenSafely(det, targetOpen) {
  const want = Boolean(targetOpen);
  if (det.open !== want) {
    det._programmaticOpen = want;
    det.open = want;
  }
}

function applySubgroupOverridesToTree(rootEl, turnKey) {
  if (!rootEl || typeof rootEl.querySelectorAll !== 'function') return;
  const detailsList = rootEl.querySelectorAll('details.act-subgroup');
  detailsList.forEach((det, idx) => {
    det._generatedOpen = det.hasAttribute('open');
    const key = getSubgroupKey(det, turnKey, idx);
    if (subgroupOpenOverrides.has(key)) {
      setDetailsOpenSafely(det, subgroupOpenOverrides.get(key));
    }
  });
}

function syncElementAttributes(curEl, nextEl, skipSet = new Set()) {
  for (const attr of Array.from(curEl.attributes)) {
    if (skipSet.has(attr.name)) continue;
    if (!nextEl.hasAttribute(attr.name)) {
      curEl.removeAttribute(attr.name);
    }
  }
  for (const attr of Array.from(nextEl.attributes)) {
    if (skipSet.has(attr.name)) continue;
    if (curEl.getAttribute(attr.name) !== attr.value) {
      curEl.setAttribute(attr.name, attr.value);
    }
  }
}

function getLivePrimitiveRole(el) {
  if (!el || el.nodeType !== 1) return '';
  if (el.classList.contains('cc-spark-svg')) return 'starburst:svg';
  if (el.classList.contains('cc-starburst')) return 'starburst:el';
  if (el.classList.contains('cc-spark-spinner')) return 'starburst:glyph';
  if (el.classList.contains('ai-orb-spinner')) return 'starburst:orb';
  if (el.classList.contains('agent-spinner')) return 'spinner:agent';
  if (el.classList.contains('cc-live-action')) return 'label:live-action';
  if (el.classList.contains('cc-shimmer-word') || el.classList.contains('ai-whimsy-word')) return 'label:shimmer';
  if (el.classList.contains('chat-thinking-dot')) return 'chat:dot';
  if (el.classList.contains('chat-thinking-label')) return 'label:chat-static';
  if (el.classList.contains('acts-label')) return 'label:acts';
  if (el.classList.contains('acts-toggle')) return 'acts:toggle';
  if (el.classList.contains('acts-caret')) return 'acts:caret';
  if (el.classList.contains('acts-elapsed') || el.classList.contains('acts-live-elapsed')) return 'acts:elapsed';
  return '';
}

function isLabelRole(role) {
  return role === 'label:live-action' || role === 'label:shimmer' || role === 'label:acts' || role === 'label:chat-static';
}

function isStarburstRole(role) {
  return (
    role === 'starburst:svg' ||
    role === 'starburst:el' ||
    role === 'starburst:glyph' ||
    role === 'starburst:orb' ||
    role === 'spinner:agent'
  );
}

function canMatchLiveChild(curNode, nextNode) {
  if (!curNode || !nextNode || curNode.nodeType !== nextNode.nodeType) return false;
  if (curNode.nodeType === 3) return true;
  if (curNode.nodeType !== 1) return false;
  if (curNode.tagName !== nextNode.tagName) return false;
  const r1 = getLivePrimitiveRole(curNode);
  const r2 = getLivePrimitiveRole(nextNode);
  if (r1 && r2) {
    if (r1 === r2) return true;
    if (isLabelRole(r1) && isLabelRole(r2)) return true;
  }
  const c1 = (typeof curNode.className === 'string' ? curNode.className : (curNode.getAttribute?.('class') || '')).split(/\s+/)[0] || '';
  const c2 = (typeof nextNode.className === 'string' ? nextNode.className : (nextNode.getAttribute?.('class') || '')).split(/\s+/)[0] || '';
  return c1 === c2;
}

function reconcileLabelElement(curEl, nextEl) {
  const wasWhimsy = isWhimsyCyclingEl(curEl);
  const nextIsWhimsy = isWhimsyCyclingEl(nextEl);
  const nextIsShimmer =
    nextIsWhimsy ||
    nextEl.classList.contains('cc-shimmer-word') ||
    nextEl.classList.contains('cc-live-action');

  const skip = new Set(['style']);
  if (wasWhimsy && nextIsWhimsy) {
    skip.add('data-text');
    skip.add('aria-label');
  }
  const preserveSwapping = wasWhimsy && nextIsWhimsy && curEl.classList.contains('is-swapping');
  syncElementAttributes(curEl, nextEl, skip);
  if (preserveSwapping) curEl.classList.add('is-swapping');

  if (nextIsWhimsy) {
    if (!wasWhimsy || !curEl.dataset.ccText || !curEl.querySelector('.cc-char')) {
      applyShimmerChars(curEl, getWhimsyTextForElement(curEl));
    }
    return;
  }

  if (nextIsShimmer) {
    const nextText = nextEl.getAttribute('data-text') || nextEl.textContent || '';
    applyShimmerChars(curEl, nextText);
    return;
  }

  delete curEl.dataset.ccText;
  curEl.removeAttribute('aria-label');
  curEl.style.removeProperty('--char-count');
  if (nextEl.children.length > 0) {
    if (curEl.innerHTML !== nextEl.innerHTML) curEl.innerHTML = nextEl.innerHTML;
  } else if (curEl.textContent !== nextEl.textContent) {
    curEl.textContent = nextEl.textContent;
  }
}

function reconcilePreservingLivePrimitives(curEl, nextEl) {
  if (!curEl || !nextEl) return;
  const engineSkip = new Set(['data-cc-step', 'data-cc-glyph', 'data-cc-phase', 'style']);
  syncElementAttributes(curEl, nextEl, engineSkip);

  const curNodes = Array.from(curEl.childNodes);
  const nextChildren = Array.from(nextEl.childNodes);
  const used = new Set();
  const pairs = [];

  for (let i = 0; i < nextChildren.length; i++) {
    const nextChild = nextChildren[i];
    let match = null;
    if (curNodes[i] && !used.has(curNodes[i]) && canMatchLiveChild(curNodes[i], nextChild)) {
      match = curNodes[i];
    } else {
      for (let j = 0; j < curNodes.length; j++) {
        if (!used.has(curNodes[j]) && canMatchLiveChild(curNodes[j], nextChild)) {
          match = curNodes[j];
          break;
        }
      }
    }
    if (match) used.add(match);
    pairs.push({ nextChild, match });
  }

  for (const child of curNodes) {
    if (!used.has(child)) child.remove();
  }

  for (let i = 0; i < pairs.length; i++) {
    const { nextChild, match } = pairs[i];
    if (!match) {
      const ref = curEl.childNodes[i] || null;
      curEl.insertBefore(nextChild, ref);
      continue;
    }

    const ref = curEl.childNodes[i] || null;
    if (match !== ref) {
      curEl.insertBefore(match, ref);
    }

    if (nextChild.nodeType === 3) {
      if (match.nodeValue !== nextChild.nodeValue) {
        match.nodeValue = nextChild.nodeValue;
      }
      continue;
    }

    const role = getLivePrimitiveRole(nextChild);
    if (isStarburstRole(role)) {
      const preserveBloom = match.classList.contains('is-bloom');
      const preserveAlt = match.classList.contains('is-alt');
      syncElementAttributes(match, nextChild, engineSkip);
      if (preserveBloom) match.classList.add('is-bloom');
      if (preserveAlt) match.classList.add('is-alt');
      continue;
    }

    if (isLabelRole(role)) {
      reconcileLabelElement(match, nextChild);
      continue;
    }

    const hasNestedLive =
      role === 'acts:toggle' ||
      Boolean(
        match.querySelector?.('.cc-spark-svg, .cc-starburst, .cc-spark-spinner, .ai-orb-spinner, .cc-shimmer-word, .ai-whimsy-word, .cc-live-action') ||
        nextChild.querySelector?.('.cc-spark-svg, .cc-starburst, .cc-spark-spinner, .ai-orb-spinner, .cc-shimmer-word, .ai-whimsy-word, .cc-live-action')
      );

    if (hasNestedLive) {
      reconcilePreservingLivePrimitives(match, nextChild);
    } else {
      syncElementAttributes(match, nextChild);
      if (match.innerHTML !== nextChild.innerHTML) {
        match.innerHTML = nextChild.innerHTML;
      }
    }
  }
}

function reconcileActivityRowElement(curRow, nextRow) {
  const curDetails = curRow.querySelector('.tool-row-details, .reasoning-expanded');
  const prevScrollTop = curDetails ? curDetails.scrollTop : 0;
  const hasLiveChild = Boolean(
    curRow.querySelector('.cc-spark-svg, .cc-starburst, .cc-spark-spinner, .cc-shimmer-word, .ai-whimsy-word, .cc-live-action') ||
    nextRow.querySelector('.cc-spark-svg, .cc-starburst, .cc-spark-spinner, .cc-shimmer-word, .ai-whimsy-word, .cc-live-action')
  );
  if (hasLiveChild) {
    reconcilePreservingLivePrimitives(curRow, nextRow);
  } else {
    syncElementAttributes(curRow, nextRow);
    if (curRow.innerHTML !== nextRow.innerHTML) {
      curRow.innerHTML = nextRow.innerHTML;
    }
  }
  if (prevScrollTop > 0) {
    const nextDetails = curRow.querySelector('.tool-row-details, .reasoning-expanded');
    if (nextDetails) nextDetails.scrollTop = prevScrollTop;
  }
}

function reconcileSubgroupElement(curDet, nextDet, key) {
  const prevGeneratedOpen = Boolean(curDet._generatedOpen);
  const nextGeneratedOpen = nextDet.hasAttribute('open');
  syncElementAttributes(curDet, nextDet, new Set(['open']));
  curDet._generatedOpen = nextGeneratedOpen;

  let targetOpen;
  if (subgroupOpenOverrides.has(key)) {
    targetOpen = subgroupOpenOverrides.get(key);
  } else if (curDet.open && !prevGeneratedOpen) {
    // Preserve open attribute set outside our own auto-open tracking
    targetOpen = true;
  } else {
    targetOpen = nextGeneratedOpen;
  }
  setDetailsOpenSafely(curDet, targetOpen);

  const curSum = Array.from(curDet.children).find((c) => c.tagName === 'SUMMARY' && c.classList.contains('act-subgroup-sum'));
  const nextSum = Array.from(nextDet.children).find((c) => c.tagName === 'SUMMARY' && c.classList.contains('act-subgroup-sum'));
  if (curSum && nextSum) {
    reconcilePreservingLivePrimitives(curSum, nextSum);
  }

  const curBody = Array.from(curDet.children).find((c) => c.classList.contains('act-subgroup-body'));
  const nextBody = Array.from(nextDet.children).find((c) => c.classList.contains('act-subgroup-body'));
  if (curBody && nextBody) {
    reconcileActsRows(curBody, nextBody, key);
  } else if (!curBody && nextBody) {
    curDet.appendChild(nextBody);
  } else if (curBody && !nextBody) {
    curBody.remove();
  }
}

function getActRowId(el) {
  if (!el || el.nodeType !== 1) return '';
  if (el.hasAttribute('data-id')) return el.getAttribute('data-id') || '';
  const holder = el.querySelector('[data-id]');
  return holder ? (holder.getAttribute('data-id') || '') : '';
}

function reconcileActsRows(curList, nextList, turnKey) {
  syncElementAttributes(curList, nextList);
  const curChildren = Array.from(curList.children);
  const curSubgroupsByKey = new Map();
  const curByDataId = new Map();

  curChildren.forEach((child, idx) => {
    if (child.tagName === 'DETAILS' && child.classList.contains('act-subgroup')) {
      const k = getSubgroupKey(child, turnKey, idx);
      if (k && !curSubgroupsByKey.has(k)) curSubgroupsByKey.set(k, child);
    } else {
      const id = getActRowId(child);
      if (id && !curByDataId.has(id)) curByDataId.set(id, child);
    }
  });

  const used = new Set();
  const nextChildren = Array.from(nextList.children);
  const pairs = [];

  for (let i = 0; i < nextChildren.length; i++) {
    const nextChild = nextChildren[i];
    let match = null;
    let sgKey = '';

    if (nextChild.tagName === 'DETAILS' && nextChild.classList.contains('act-subgroup')) {
      sgKey = getSubgroupKey(nextChild, turnKey, i);
      const byKey = curSubgroupsByKey.get(sgKey);
      if (byKey && !used.has(byKey)) {
        match = byKey;
      } else {
        const atIdx = curChildren[i];
        if (atIdx && !used.has(atIdx) && atIdx.tagName === 'DETAILS' && atIdx.classList.contains('act-subgroup')) {
          match = atIdx;
        }
      }
    } else {
      const rowId = getActRowId(nextChild);
      if (rowId && curByDataId.has(rowId) && !used.has(curByDataId.get(rowId))) {
        match = curByDataId.get(rowId);
      } else {
        const atIdx = curChildren[i];
        if (
          atIdx &&
          !used.has(atIdx) &&
          atIdx.tagName === nextChild.tagName &&
          !atIdx.classList.contains('act-subgroup') &&
          ((typeof atIdx.className === 'string' ? atIdx.className : (atIdx.getAttribute?.('class') || '')).split(/\s+/)[0] || '') ===
            ((typeof nextChild.className === 'string' ? nextChild.className : (nextChild.getAttribute?.('class') || '')).split(/\s+/)[0] || '')
        ) {
          const atIdxId = getActRowId(atIdx);
          if (!rowId || !atIdxId || rowId === atIdxId) {
            match = atIdx;
          }
        }
      }
    }

    if (match) used.add(match);
    pairs.push({ nextChild, match, sgKey });
  }

  for (const child of curChildren) {
    if (!used.has(child)) child.remove();
  }

  for (let i = 0; i < pairs.length; i++) {
    const { nextChild, match, sgKey } = pairs[i];
    if (!match) {
      if (nextChild.tagName === 'DETAILS' && nextChild.classList.contains('act-subgroup')) {
        applySubgroupOverridesToTree(nextChild, turnKey);
      }
      const ref = curList.children[i] || null;
      curList.insertBefore(nextChild, ref);
      continue;
    }

    const ref = curList.children[i] || null;
    if (match !== ref) curList.insertBefore(match, ref);
    if (nextChild.tagName === 'DETAILS' && nextChild.classList.contains('act-subgroup')) {
      reconcileSubgroupElement(match, nextChild, sgKey);
    } else if (match.classList.contains('acts-live-foot')) {
      reconcilePreservingLivePrimitives(match, nextChild);
    } else {
      reconcileActivityRowElement(match, nextChild);
    }
  }
}

function getActsChildRole(el) {
  if (!el || el.nodeType !== 1) return '';
  if (el.classList.contains('acts-head-row')) return 'head';
  if (el.classList.contains('acts-list')) return 'list';
  if (el.classList.contains('acts-live-foot')) return 'live-foot';
  if (el.classList.contains('acts-files-bar') || el.classList.contains('files-changed-bar')) return 'files-bar';
  const cls = typeof el.className === 'string' ? el.className : (el.getAttribute?.('class') || '');
  return `other:${el.tagName}:${cls.split(/\s+/)[0] || ''}`;
}

function reconcileActsContainer(existing, nextNode, turnIdx) {
  syncElementAttributes(existing, nextNode);
  const turnKey = getTurnKey(nextNode, turnIdx);
  const curChildren = Array.from(existing.children);
  const curByRole = new Map();
  for (const child of curChildren) {
    const role = getActsChildRole(child);
    if (!curByRole.has(role)) curByRole.set(role, child);
  }

  const used = new Set();
  const nextChildren = Array.from(nextNode.children);
  const pairs = [];

  for (let i = 0; i < nextChildren.length; i++) {
    const nextChild = nextChildren[i];
    const role = getActsChildRole(nextChild);
    const candidate = curByRole.get(role);
    const match = candidate && !used.has(candidate) ? candidate : null;
    if (match) used.add(match);
    pairs.push({ nextChild, role, match });
  }

  for (const child of curChildren) {
    if (!used.has(child)) child.remove();
  }

  for (let i = 0; i < pairs.length; i++) {
    const { nextChild, role, match } = pairs[i];
    if (!match) {
      if (role === 'list') {
        applySubgroupOverridesToTree(nextChild, turnKey);
      }
      const ref = existing.children[i] || null;
      existing.insertBefore(nextChild, ref);
      continue;
    }

    const ref = existing.children[i] || null;
    if (match !== ref) existing.insertBefore(match, ref);
    if (role === 'head' || role === 'live-foot') {
      reconcilePreservingLivePrimitives(match, nextChild);
    } else if (role === 'list') {
      reconcileActsRows(match, nextChild, turnKey);
    } else {
      syncElementAttributes(match, nextChild);
      if (match.innerHTML !== nextChild.innerHTML) {
        match.innerHTML = nextChild.innerHTML;
      }
    }
  }
}

function patchTranscriptBlocks(container, blocks, isBusy = false, animateNew = false) {
  if (!container) return;
  const tpl = document.createElement('template');
  isPatchingDom = true;
  try {
    while (container.children.length > blocks.length) {
      const last = container.lastElementChild;
      if (last._streamState && last._streamState.rafId) {
        cancelAnimationFrame(last._streamState.rafId);
      }
      last.remove();
    }
    for (let i = 0; i < blocks.length; i++) {
      const html = blocks[i];
      const existing = container.children[i];
      const isLastBlock = i === blocks.length - 1;
      if (existing && existing._rawHtml === html) {
        if (existing._streamState && (!isBusy || !isLastBlock)) {
          existing._streamState.finishing = true;
        }
        continue;
      }
      tpl.innerHTML = html;
      const nextNode = tpl.content.firstElementChild;
      if (!nextNode) continue;

      const isAssistant =
        nextNode.classList.contains('msg') &&
        nextNode.classList.contains('assistant');
      const isLastAssistant = isLastBlock && isAssistant;
      const canStreamInPlace =
        existing &&
        isAssistant &&
        existing.classList.contains('msg') &&
        existing.classList.contains('assistant') &&
        (Boolean(existing._streamState) || (isLastAssistant && (isBusy || animateNew)));

      if (canStreamInPlace) {
        existing._rawHtml = html;
        updateStreamingArticleInPlace(existing, nextNode, isBusy && isLastAssistant);
        continue;
      }

      if (
        existing &&
        existing.classList.contains('acts') &&
        nextNode.classList.contains('acts')
      ) {
        existing._rawHtml = html;
        reconcileActsContainer(existing, nextNode, i);
        continue;
      }

      if (
        existing &&
        existing.classList.contains('acts-live-foot') &&
        nextNode.classList.contains('acts-live-foot')
      ) {
        existing._rawHtml = html;
        reconcilePreservingLivePrimitives(existing, nextNode);
        continue;
      }

      if (nextNode.classList.contains('acts')) {
        applySubgroupOverridesToTree(nextNode, getTurnKey(nextNode, i));
      }

      nextNode._rawHtml = html;
      if (existing) {
        // Preserve an active stream if compaction or an inserted notice shifts blocks around.
        const prevStream = existing._streamState;
        if (prevStream && prevStream.rafId) {
          cancelAnimationFrame(prevStream.rafId);
        }
        if (isAssistant && prevStream && prevStream.revealedChars > 0) {
          container.replaceChild(nextNode, existing);
          const liveProse = nextNode.querySelector('.prose');
          const targetProse = liveProse ? liveProse.cloneNode(true) : null;
          if (liveProse && targetProse) {
            const total = countProseChars(targetProse);
            liveProse.innerHTML = '';
            const st = ensureArticleStreamState(nextNode);
            st.targetProse = targetProse;
            st.totalChars = total;
            st.revealedChars = Math.min(prevStream.revealedChars, total);
            st.finishing = !isBusy || !isLastBlock;
            st.nextAt = performance.now();
            nextNode.classList.add('is-streaming');
            st.rafId = requestAnimationFrame(() => stepArticleStream(nextNode));
          }
        } else {
          container.replaceChild(nextNode, existing);
          if (isAssistant && isLastAssistant && (isBusy || animateNew)) {
            startArticleStreamFromZero(nextNode, isBusy);
          }
        }
      } else {
        container.appendChild(nextNode);
        if (animateNew) {
          playEnterMorph(nextNode, 'msg');
        }
        if (isAssistant && (isBusy || animateNew)) {
          startArticleStreamFromZero(nextNode, isBusy);
        }
      }
    }
    syncLiveActivityWidgets(container);
  } finally {
    isPatchingDom = false;
  }
}

function patchRegion(id, html) {
  const el = document.getElementById(id);
  if (!el) return false;
  if (el._lastHtml === html || el.innerHTML === html) return false;
  const focus = el.contains(document.activeElement) ? captureFocus() : null;
  isPatchingDom = true;
  try {
    el.innerHTML = html;
    el._lastHtml = html;
  } finally {
    isPatchingDom = false;
  }
  if (focus) restoreFocus(focus);
  return true;
}

function renderContextRingSvg(percent = 0) {
  const pct = Math.min(100, Math.max(0, Number(percent) || 0));
  const r = 7;
  const c = 2 * Math.PI * r;
  const offset = c * (1 - pct / 100);
  const stroke = pct >= 85 ? 'var(--danger)' : pct >= 70 ? 'var(--warning)' : 'var(--muted)';
  return `<svg width="18" height="18" viewBox="0 0 20 20" aria-hidden="true">
    <circle cx="10" cy="10" r="${r}" fill="none" stroke="var(--border)" stroke-width="2.2" />
    <circle cx="10" cy="10" r="${r}" fill="none" stroke="${stroke}" stroke-width="2.2" stroke-linecap="round" stroke-dasharray="${c.toFixed(2)}" stroke-dashoffset="${offset.toFixed(2)}" transform="rotate(-90 10 10)" />
  </svg>`;
}

function getHubClockInfo() {
  const now = new Date();
  const h24 = now.getHours();
  const period = h24 < 5 ? 'night' : h24 < 12 ? 'morning' : h24 < 17 ? 'afternoon' : 'evening';
  const h12 = h24 % 12 || 12;
  const mins = String(now.getMinutes()).padStart(2, '0');
  const meridiem = h24 >= 12 ? 'PM' : 'AM';
  return { hm: `${h12}:${mins}`, meridiem, period };
}

function patchTopBar(s) {
  const slot = document.getElementById('topbar-slot');
  if (!slot) return;
  if (!document.getElementById('tb-leading-slot')) {
    slot.innerHTML = `<header class="studio-topbar" data-drag-strip="1">
      <div id="tb-leading-slot" class="studio-topbar-left"></div>
      <div id="tb-center-slot" style="display:flex;justify-content:center;min-width:0"></div>
      <div id="tb-right-slot" class="studio-topbar-right">
        <div id="tb-controls-slot" style="display:inline-flex;align-items:center;gap:6px"></div>
        <div id="tb-win-slot" class="window-controls"></div>
      </div>
    </header>`;
  }

  const openTabs = s.openTabs || [];
  const activeTab = openTabs.find((t) => t.active) || {};
  const hasErr = Boolean(s.noticeIsError) || /error|failed/i.test(s.status || '');

  const codeMode = (s.codeChatMode ?? 0) === 0;
  patchRegion('tb-leading-slot', `<button type="button" class="studio-brand-pill" data-action="go-home" title="Wiggle Studio Home" aria-label="Wiggle Studio Home">
      ${wiggleBrandLockupHtml(19)}
    </button>
    <button type="button" class="icon-button quiet${s.sidebarOpen ? ' is-active' : ''}" data-action="toggle-sidebar" title="${s.sidebarOpen ? 'Collapse left sidebar (Ctrl+B)' : 'Expand left sidebar (Ctrl+B)'}" aria-label="${s.sidebarOpen ? 'Collapse left sidebar' : 'Expand left sidebar'}" aria-pressed="${s.sidebarOpen ? 'true' : 'false'}">${icon('panelLeft')}</button>
    <div style="position:relative">
      <button type="button" class="studio-session-pill" data-action="toggle-thread-menu" title="${codeMode ? 'Open sessions & tabs' : 'Open chats'}">
        <span class="studio-status-dot${s.isBusy || activeTab.running ? ' busy' : hasErr ? ' error' : ''}"></span>
        <span style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(s.activeName || (codeMode ? 'New thread' : 'New chat'))}</span>
        ${icon('chevronDown')}
      </button>
      ${localPop.threadMenu ? `<div class="header-menu" data-pop-key="threadMenu" style="top:calc(100% + 6px);left:0;right:auto;min-width:260px">
        <div class="header-menu-label">${codeMode ? 'Open threads' : 'Open chats'} (${openTabs.length})</div>
        ${openTabs.map((t) => `<div style="display:flex;align-items:center">
          <button type="button" class="header-menu-item" style="flex:1" data-action="select-tab" data-id="${t.sessionId}">
            ${t.running ? '<span class="threads-row-dot running"></span>' : t.unread ? '<span class="threads-row-dot" style="background:var(--ok,#4ade80)"></span>' : (codeMode && t.hasBranch) ? icon('gitFork') : ''}
            <span style="flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${esc(t.title)}</span>
            ${t.active ? `<span class="header-menu-check">${icon('check')}</span>` : ''}
          </button>
          <button type="button" class="icon-button quiet" data-action="close-tab" data-id="${t.sessionId}">${icon('x')}</button>
        </div>`).join('')}
        <div class="header-menu-sep"></div>
        <button type="button" class="header-menu-item" data-action="new-tab">${icon('plus')} <span>${codeMode ? 'New thread tab' : 'New chat'}</span></button>
      </div>` : ''}
    </div>`);

  patchRegion('tb-center-slot', `<button type="button" class="studio-omni-btn" data-action="toggle-cmdk" title="Command Palette (Ctrl+K)">
      ${icon('search')}
      <span>${codeMode ? 'Search chats, files, models &amp; commands...' : 'Search chats, artifacts &amp; models...'}</span>
      <kbd class="wiggle-kbd">Ctrl K</kbd>
    </button>`);

  patchRegion('tb-controls-slot', `<div class="mode-pills" title="Agent mode">
      <button type="button" class="mode-pill${codeMode ? ' active' : ''}" data-action="set-code-chat" data-val="0">Code</button>
      <button type="button" class="mode-pill${!codeMode ? ' active' : ''}" data-action="set-code-chat" data-val="1">Chat</button>
    </div>
    <div style="position:relative">
      <button type="button" class="studio-session-pill" data-action="toggle-manage-menu" title="Session & engine actions">
        <span>Actions</span>
        ${icon('chevronDown')}
      </button>
      ${localPop.manageMenu ? `<div class="header-menu" data-pop-key="manageMenu" style="top:calc(100% + 6px);right:0;min-width:228px">
        <button type="button" class="header-menu-item" data-action="fork-session">${icon('gitFork')} <span>${codeMode ? 'Fork thread' : 'Fork chat'}</span></button>
        ${!codeMode ? `<button type="button" class="header-menu-item" data-action="export-chat">${icon('download')} <span>Export chat (.md)</span></button><button type="button" class="header-menu-item" data-action="copy-conversation">${icon('copy')} <span>Copy full conversation</span></button>` : ''}
        <button type="button" class="header-menu-item" data-action="compact-context">${icon('sparkles')} <span>Compact context</span></button>
        ${codeMode
          ? `<button type="button" class="header-menu-item" data-action="run-review">${icon('fileDiff')} <span>Run code review</span></button>`
          : `<button type="button" class="header-menu-item" data-action="clear-chat">${icon('trash2')} <span>Clear chat</span></button>`}
        <div class="header-menu-sep"></div>
        ${codeMode ? `<button type="button" class="header-menu-item" data-action="open-external-terminal">${icon('terminal')} <span>Open external shell</span></button>` : ''}
        <button type="button" class="header-menu-item" data-action="restart-engine">${icon('refreshCw')} <span>Restart engine</span></button>
      </div>` : ''}
    </div>
    <button type="button" class="icon-button quiet${s.auxOpen ? ' is-active' : ''}" data-action="toggle-aux" title="${codeMode ? (s.auxOpen ? 'Collapse right sidebar (Ctrl+\\)' : 'Expand right sidebar (Ctrl+\\)') : (s.auxOpen ? 'Hide artifacts & preview' : 'Show artifacts & preview')}" aria-label="${s.auxOpen ? 'Collapse right sidebar' : 'Expand right sidebar'}" aria-pressed="${s.auxOpen ? 'true' : 'false'}">${icon('panelRight')}</button>`);

  patchRegion('tb-win-slot', `<button type="button" class="window-control window-control-min" data-action="win-min" title="Minimize" aria-label="Minimize"><svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M2.6 6h6.8"/></svg></button>
    <button type="button" class="window-control window-control-max" data-action="win-max" title="${s.isMaximized ? 'Restore' : 'Maximize'}" aria-label="${s.isMaximized ? 'Restore' : 'Maximize'}"><svg viewBox="0 0 12 12" fill="currentColor"><path d="M3.2 8.8V4.6l4.2 4.2H3.2zm5.6-5.6v4.2L4.6 3.2h4.2z"/></svg></button>
    <button type="button" class="window-control window-control-close" data-action="win-close" title="Close" aria-label="Close"><svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M3.2 3.2l5.6 5.6M8.8 3.2L3.2 8.8"/></svg></button>`);
}

function renderRail(s) {
  const isChatMode = (s.codeChatMode ?? 0) === 1;
  const isHomeActive = !s.settingsOpen && (!s.items || s.items.length === 0);
  const diffCount = (s.changedFiles || []).length;
  const unread = s.unreadCount || 0;
  const dockTools = [
    { id: 0, ico: 'globe', label: 'Local Browser', badge: '' },
    { id: 1, ico: 'files', label: 'Files Explorer', badge: '' },
    { id: 2, ico: 'terminal', label: 'Interactive Terminal', badge: '' },
    { id: 3, ico: 'fileDiff', label: 'Changes & Git Diff', badge: diffCount ? (diffCount > 99 ? '99+' : String(diffCount)) : '' },
    { id: 4, ico: 'barChart', label: 'Usage & Quota', badge: '' },
    { id: 5, ico: 'bookOpen', label: 'Workspace Skills', badge: '' },
  ].filter((t) => !isChatMode || ![1, 2, 3].includes(t.id));
  return `<aside class="studio-dock" aria-label="Activity dock">
    <div class="studio-dock-group" data-morph-group="dock-top">
      <button type="button" class="studio-dock-btn${isHomeActive ? ' is-active' : ''}" data-action="go-home" title="Studio Home">${icon('home')}</button>
      <button type="button" class="studio-dock-btn${s.sidebarOpen && !s.settingsOpen ? ' is-active' : ''}" data-action="toggle-sidebar" title="Toggle Threads Drawer (Ctrl+B)">${icon('panelLeft')}</button>
      <div class="studio-dock-sep"></div>
      ${dockTools.map((t) => {
        const active = Boolean(s.auxOpen && !s.settingsOpen && s.rightTab === t.id);
        return `<button type="button" class="studio-dock-btn${active ? ' is-active' : ''}" data-action="switch-right-tab" data-dock-toggle="1" data-id="${t.id}" title="${t.label}" aria-label="${t.label}">
          ${icon(t.ico)}
          ${t.badge ? `<span class="studio-dock-badge">${t.badge}</span>` : ''}
        </button>`;
      }).join('')}
    </div>
    <div class="studio-dock-group">
      <button type="button" class="studio-dock-btn" data-action="toggle-theme" title="${s.isLight ? 'Switch to Dark Studio theme' : 'Switch to Alabaster Light theme'}">${icon(s.isLight ? 'moon' : 'sun')}</button>
      <div style="position:relative">
        <button type="button" class="studio-dock-btn${localPop.bellMenu ? ' is-active' : ''}" data-action="toggle-bell" title="Notifications (${unread} unread)">
          ${icon('bell')}
          ${unread > 0 ? `<span class="studio-dock-badge">${unread > 9 ? '9+' : unread}</span>` : ''}
        </button>
        ${localPop.bellMenu ? `<div class="header-menu" data-pop-key="bellMenu" style="left:calc(100% + 10px);right:auto;bottom:0;top:auto;min-width:290px;max-height:360px;overflow-y:auto">
          <div style="display:flex;align-items:center;justify-content:space-between;padding:4px 8px">
            <span class="header-menu-label" style="padding:0">Notifications</span>
            <div style="display:flex;gap:6px">
              ${(s.notifications || []).length ? `<button type="button" class="btn" style="min-height:20px;margin:0;padding:0 6px;font-size:var(--font-size-caption)" data-action="clear-notifications">Clear</button>` : ''}
              <button type="button" class="btn" style="min-height:20px;margin:0;padding:0 6px;font-size:var(--font-size-caption)" data-action="open-settings-sec" data-sec="1">Settings</button>
            </div>
          </div>
          <div class="header-menu-note">${esc(s.engineInfo)} · ${esc(s.status)}</div>
          ${(s.notifications || []).slice(0, 8).map((n) => `<div style="padding:6px 8px;border-top:1px solid var(--border);font-size:var(--font-size-ui)">
            <div style="display:flex;justify-content:space-between;gap:6px;font-weight:500;color:${n.kind === 'error' ? 'var(--danger-text)' : 'var(--text)'}">
              <span>${esc(n.title)}</span>
              <span style="font-size:var(--font-size-caption);color:var(--faint)">${esc(n.time)}</span>
            </div>
            <div style="font-size:var(--font-size-label);color:var(--muted);margin-top:2px">${esc(n.detail)}</div>
          </div>`).join('') || (s.notice
            ? `<div style="padding:6px 8px;font-size:var(--font-size-ui);color:${s.noticeIsError ? 'var(--danger-text)' : 'var(--text)'}">${esc(s.notice)}</div>`
            : '<div style="padding:8px;font-size:var(--font-size-label);color:var(--faint)">No notifications yet.</div>')}
        </div>` : ''}
      </div>
      ${(() => {
        const updStatus = String(s.updateStatus || 'idle');
        const hasUpdate = updStatus === 'available' || updStatus === 'downloading' || updStatus === 'verifying' || updStatus === 'ready' || updStatus === 'installing' || (updStatus === 'error' && Boolean(s.updateVersion));
        return hasUpdate ? `<div style="display:flex;flex-direction:column;align-items:center;gap:4px;padding:4px 0 8px">
          <span style="font-size:10px;font-weight:600;color:var(--text);text-align:center;line-height:1.2">New version<br>Available</span>
          <button type="button" class="btn" style="min-height:20px;margin:0;padding:0 6px;font-size:10px" data-action="open-update-modal">More details</button>
        </div>` : '';
      })()}
      <button id="sb-settings-btn" type="button" class="studio-dock-btn${s.settingsOpen ? ' is-active' : ''}" data-action="open-settings" title="Settings">${icon('settings')}</button>
      <button id="sb-help-btn" type="button" class="studio-dock-btn${s.helpModalOpen ? ' is-active' : ''}" data-action="open-help" title="Help &amp; Shortcuts">${icon('helpCircle')}</button>
      <div style="position:relative">
        <button type="button" class="studio-avatar-btn" data-action="toggle-account-menu" title="Account &amp; Quota (${(s.usageRemaining >= 0 ? s.usageRemaining : 100)}% remaining)">TW</button>
        ${localPop.accountMenu ? `<div class="header-menu" data-pop-key="accountMenu" style="left:calc(100% + 10px);right:auto;bottom:0;top:auto;min-width:240px">
          <div style="padding:8px 10px">
            <div style="font-weight:600;font-size:var(--font-size-ui)">${esc(s.gitAuthor || 'Local Workspace User')}</div>
            <div style="font-size:var(--font-size-label);color:var(--muted);margin-top:2px">Quota: ${s.usageRemaining >= 0 ? s.usageRemaining + '%' : 'Unlimited'} · Streak: ${s.streakDays || 0}d · Today: ${esc(s.dailyHoursLabel)}</div>
          </div>
          <div class="header-menu-sep"></div>
          <button type="button" class="header-menu-item" data-action="open-settings-sec" data-sec="2">${icon('user')} <span>Account &amp; Identity</span></button>
          <button type="button" class="header-menu-item" data-action="open-settings-sec" data-sec="4">${icon('barChart')} <span>Usage &amp; Quota</span></button>
          <button type="button" class="header-menu-item" data-action="open-settings-sec" data-sec="5">${icon('creditCard')} <span>Billing &amp; Plan</span></button>
        </div>` : ''}
      </div>
    </div>
  </aside>`;
}

function renderSidebarUtils(s) {
  const unread = (s.notifications || []).filter((n) => !n.read).length;
  return `<button type="button" class="sb-util-btn" data-action="toggle-theme" title="${s.isLight ? 'Switch to Dark Studio theme' : 'Switch to Alabaster Light theme'}">${icon(s.isLight ? 'moon' : 'sun')}</button>
    <div style="position:relative">
      <button type="button" class="sb-util-btn${localPop.bellMenu ? ' is-active' : ''}" data-action="toggle-bell" title="Notifications (${unread} unread)">
        ${icon('bell')}
        ${unread > 0 ? `<span class="studio-dock-badge">${unread > 9 ? '9+' : unread}</span>` : ''}
      </button>
      ${localPop.bellMenu ? `<div class="header-menu" data-pop-key="bellMenu" style="left:-36px;right:auto;bottom:calc(100% + 10px);top:auto;width:228px;max-height:320px;overflow-y:auto">
        <div style="display:flex;align-items:center;justify-content:space-between;padding:4px 8px">
          <span class="header-menu-label" style="padding:0">Notifications</span>
          <div style="display:flex;gap:6px">
            ${(s.notifications || []).length ? `<button type="button" class="btn" style="min-height:20px;margin:0;padding:0 6px;font-size:var(--font-size-caption)" data-action="clear-notifications">Clear</button>` : ''}
            <button type="button" class="btn" style="min-height:20px;margin:0;padding:0 6px;font-size:var(--font-size-caption)" data-action="open-settings-sec" data-sec="1">Settings</button>
          </div>
        </div>
        <div class="header-menu-note">${esc(s.engineInfo)} · ${esc(s.status)}</div>
        ${(s.notifications || []).slice(0, 8).map((n) => `<div style="padding:6px 8px;border-top:1px solid var(--border);font-size:var(--font-size-ui)">
          <div style="display:flex;justify-content:space-between;gap:6px;font-weight:500;color:${n.kind === 'error' ? 'var(--danger-text)' : 'var(--text)'}">
            <span>${esc(n.title)}</span>
            <span style="font-size:var(--font-size-caption);color:var(--faint)">${esc(n.time)}</span>
          </div>
          <div style="font-size:var(--font-size-label);color:var(--muted);margin-top:2px">${esc(n.detail)}</div>
        </div>`).join('') || (s.notice
          ? `<div style="padding:6px 8px;font-size:var(--font-size-ui);color:${s.noticeIsError ? 'var(--danger-text)' : 'var(--text)'}">${esc(s.notice)}</div>`
          : '<div style="padding:8px;font-size:var(--font-size-label);color:var(--faint)">No notifications yet.</div>')}
      </div>` : ''}
    </div>
    <button id="sb-settings-btn" type="button" class="sb-util-btn${s.settingsOpen ? ' is-active' : ''}" data-action="open-settings" title="Settings">${icon('settings')}</button>
    <button id="sb-help-btn" type="button" class="sb-util-btn${s.helpModalOpen ? ' is-active' : ''}" data-action="open-help" title="Help &amp; Shortcuts">${icon('helpCircle')}</button>
    <div style="position:relative">
      <button type="button" class="sb-util-avatar" data-action="toggle-account-menu" title="Account &amp; Quota (${(s.usageRemaining >= 0 ? s.usageRemaining : 100)}% remaining)">TW</button>
      ${localPop.accountMenu ? `<div class="header-menu" data-pop-key="accountMenu" style="right:0;left:auto;bottom:calc(100% + 10px);top:auto;width:222px">
        <div style="padding:8px 10px">
          <div style="font-weight:600;font-size:var(--font-size-ui)">${esc(s.gitAuthor || 'Local Workspace User')}</div>
          <div style="font-size:var(--font-size-label);color:var(--muted);margin-top:2px">Quota: ${s.usageRemaining >= 0 ? s.usageRemaining + '%' : 'Unlimited'} · Today: ${esc(s.dailyHoursLabel)}</div>
        </div>
        <div class="header-menu-sep"></div>
        <button type="button" class="header-menu-item" data-action="open-settings-sec" data-sec="2">${icon('user')} <span>Account &amp; Identity</span></button>
        <button type="button" class="header-menu-item" data-action="open-settings-sec" data-sec="4">${icon('barChart')} <span>Usage &amp; Quota</span></button>
        <button type="button" class="header-menu-item" data-action="open-settings-sec" data-sec="5">${icon('creditCard')} <span>Billing &amp; Plan</span></button>
      </div>` : ''}
    </div>`;
}

function patchSidebar(s) {
  const container = document.getElementById('left-sidebar-content');
  if (!container) return;
  const isChatMode = (s.codeChatMode ?? 0) === 1;
  if (!document.getElementById('sb-projects-slot')) {
    container.innerHTML = `<div id="sb-search-slot"></div>
      <div class="studio-sidebar-actions">
        <button type="button" class="studio-sidebar-action" data-action="new-session">
          ${icon('filePen')}
          <span class="studio-sidebar-action-label-new">${isChatMode ? 'New chat' : 'New thread'}</span>
        </button>
        <button type="button" class="studio-sidebar-action" data-action="open-new-project">
          ${icon('folderPlus')}
          <span>New project</span>
        </button>
        <button type="button" class="studio-sidebar-action" data-action="toggle-sidebar-search">
          ${icon('search')}
          <span>Search</span>
        </button>
      </div>
      <div class="studio-drawer-scroll">
        <div id="sb-projects-slot"></div>
      </div>
      <div id="sb-footer-slot" class="studio-drawer-foot sb-usage-foot">
        <div id="sb-utils-slot" class="sb-utils-row"></div>
        <div class="sb-usage-wrap">
          <div class="sb-usage-head">
            <span class="sb-usage-label">Usage remaining:</span>
            <button id="sb-pause-btn" type="button" class="sidebar-mini-btn" data-action="toggle-session-pause"></button>
          </div>
          <div class="sb-usage-row">
            <span id="sb-usage-pct" class="sb-usage-pct">100%</span>
            <div class="sb-usage-track" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="100">
              <div id="sb-usage-fill" class="sb-usage-fill" style="width:100%"></div>
            </div>
          </div>
        </div>
      </div>`;
  }

  const newBtnSpan = container.querySelector('.studio-sidebar-action-label-new');
  if (newBtnSpan) newBtnSpan.textContent = isChatMode ? 'New chat' : 'New thread';

  const showSearch = sidebarSearchOpen || Boolean((s.query || '').trim());
  patchRegion('sb-search-slot', showSearch ? `<div style="padding:0 10px 8px">
    <input id="sidebar-query-input" class="control-input" placeholder="${isChatMode ? 'Filter chats...' : 'Filter threads...'}" value="${esc(s.query)}" style="width:100%;height:28px;font-size:var(--font-size-ui)" />
  </div>` : '');

  const sessions = s.sessions || [];
  const projects = s.projects || [];
  const needle = (s.query || '').trim().toLowerCase();
  const renderThreadRow = (sess, hideFork = false) => {
    if (s.renamingId === sess.id) {
      return `<div style="padding:2px 4px">
        <input id="sidebar-rename-input" class="sidebar-rename control-input" value="${esc(sess.name)}" data-id="${sess.id}" style="width:100%;height:26px;font-size:var(--font-size-ui)" />
      </div>`;
    }
    return `<div class="sidebar-thread${sess.active ? ' active' : ''}${sess.unread ? ' unread' : ''}" role="button" tabindex="0" aria-label="${esc(sess.name)}" data-action="select-session" data-id="${sess.id}">
      ${sess.running ? '<span class="threads-row-dot running"></span>' : (!hideFork && sess.hasBranch) ? `<span class="thread-fork-ico">${icon('gitFork')}</span>` : ''}
      <span class="sidebar-thread-title">${esc(sess.name)}</span>
      <span class="sidebar-thread-actions">
        <button type="button" class="sidebar-mini-btn" data-action="begin-rename" data-id="${sess.id}" title="Rename">${icon('pencil')}</button>
        <button type="button" class="sidebar-mini-btn" data-action="archive-session" data-id="${sess.id}" title="Archive">${icon('archive')}</button>
        <button type="button" class="sidebar-mini-btn" data-action="delete-session" data-id="${sess.id}" title="Delete">${icon('x')}</button>
      </span>
    </div>`;
  };
  let listHtml = '';
  if (isChatMode) {
    const chatRows = sessions.filter((x) => {
      if (x.active && x.name === 'New chat' && !x.running && (!s.items || s.items.length === 0)) return false;
      return x.workspaceMode === 'chat';
    });
    listHtml = chatRows.length
      ? chatRows.map((sess) => renderThreadRow(sess, true)).join('')
      : '<div class="explorer-empty">No chats yet — say hi below.</div>';
  } else {
    const groupedHtml = projects.map((proj) => {
      const pSessions = sessions.filter((x) => {
        if ((x.cwd || '').toLowerCase() !== (proj.path || '').toLowerCase()) return false;
        if (x.workspaceMode === 'chat') return false;
        if (x.active && x.name === 'New chat' && !x.running && (!s.items || s.items.length === 0)) return false;
        return true;
      });
      if (needle && !pSessions.length) return '';
      return `<div>
        <div class="sidebar-project-head" role="button" tabindex="0" aria-expanded="${proj.expanded ? 'true' : 'false'}" data-action="toggle-project-expand" data-path="${esc(proj.path)}">
          ${icon(proj.expanded ? 'chevronDown' : 'chevronRight')}
          ${icon('folder')}
          <span class="proj-title">${esc(proj.name)}</span>
          <span class="sidebar-project-actions">
            <button type="button" class="sidebar-mini-btn" data-action="new-chat-project" data-path="${esc(proj.path)}" title="New thread in ${esc(proj.name)}">${icon('plus')}</button>
          </span>
        </div>
        ${proj.expanded ? pSessions.map((sess) => renderThreadRow(sess, false)).join('') : ''}
      </div>`;
    }).join('');
    listHtml = groupedHtml;
  }

  patchRegion('sb-projects-slot', listHtml || '<div class="explorer-empty">No threads yet.</div>');

  patchRegion('sb-utils-slot', renderSidebarUtils(s));
  const rawRem = Number(s.usageRemaining);
  const pct = Number.isFinite(rawRem) && rawRem >= 0 ? Math.max(0, Math.min(100, Math.round(rawRem))) : 100;
  const usagePctEl = document.getElementById('sb-usage-pct');
  const nextPctText = Number.isFinite(rawRem) && rawRem >= 0 ? `${pct}%` : '∞';
  if (usagePctEl && usagePctEl.textContent !== nextPctText) usagePctEl.textContent = nextPctText;
  const usageFillEl = document.getElementById('sb-usage-fill');
  if (usageFillEl) {
    usageFillEl.style.width = `${pct}%`;
    // Smooth color ramp: 100% green (132°) -> yellow (50°) -> orange (26°) -> 0% red (4°)
    const hue = Math.round(4 + (pct / 100) * 128);
    const hue2 = Math.max(0, hue - 12);
    usageFillEl.style.background = `linear-gradient(90deg, hsl(${hue2}, 84%, 46%), hsl(${hue}, 80%, 50%))`;
    usageFillEl.style.boxShadow = `0 0 10px hsla(${hue}, 82%, 48%, 0.35)`;
    const track = usageFillEl.parentElement;
    if (track) track.setAttribute('aria-valuenow', String(pct));
  }
  const pauseBtn = document.getElementById('sb-pause-btn');
  if (pauseBtn) {
    const nextTitle = s.sessionPaused ? 'Resume timer' : 'Pause timer';
    if (pauseBtn.getAttribute('title') !== nextTitle) pauseBtn.setAttribute('title', nextTitle);
    const nextIcon = icon(s.sessionPaused ? 'play' : 'pause');
    if (pauseBtn.innerHTML !== nextIcon) pauseBtn.innerHTML = nextIcon;
  }
}

function patchComposerSection(s, isHome) {
  const efforts = s.efforts || [];
  const branches = s.gitBranches || [];
  const modes = (s.modes && s.modes.length) ? s.modes : [
    { value: 'build', label: 'Build' },
    { value: 'plan', label: 'Plan' },
    { value: 'persistent', label: 'Persistent' },
  ];

  const isChatMode = (s.codeChatMode ?? 0) === 1;
  const intentPrompts = isChatMode
    ? [
        ['sparkles', 'Brainstorm & clarify', 'Help me brainstorm and structure ideas for...'],
        ['bookOpen', 'Explain a concept', 'Explain how this works in simple terms: '],
        ['messageSquare', 'Draft or summarize', 'Draft a concise summary or message for...'],
        ['sliders', 'Compare options', 'Compare the trade-offs between these options...'],
      ]
    : [
        ['folderOpen', 'Map repository', 'Explore this repository architecture, entry points, and modules'],
        ['fileDiff', 'Review diff', 'Inspect git status and uncommitted changes for bugs or regressions'],
        ['terminal', 'Run build & tests', 'Detect test suite, run tests, and diagnose any failures'],
        ['key', 'Inspect providers & MCP', 'Explain available model providers and configured MCP servers'],
      ];
  const recentThreads = (s.sessions || []).filter((x) => !x.active).slice(0, 3);
  const suggested = isHome
    ? `<div style="display:flex;flex-direction:column;gap:14px">
        <div class="studio-intent-pills">
          ${intentPrompts.map(([ico, lbl, prm]) => `<button type="button" class="studio-intent-pill" data-action="send-prompt" data-prompt="${esc(prm)}">
            ${icon(ico)}
            <span>${esc(lbl)}</span>
          </button>`).join('')}
        </div>
        ${recentThreads.length ? `<div class="studio-recent-row">
          <span class="studio-recent-label">Recent</span>
          ${recentThreads.map((sess) => `<button type="button" class="studio-recent-chip" data-action="select-session" data-id="${sess.id}">
            ${icon('messageSquare')}
            <span>${esc(sess.name || 'Thread')}</span>
          </button>`).join('')}
        </div>` : ''}
      </div>`
    : '';

  const todosHtml = !isChatMode && (s.todos || []).length
    ? (() => {
        const doneCount = s.todos.filter((t) => t.status === 'completed').length;
        const pct = Math.round((doneCount / s.todos.length) * 100);
        return `<div class="todo-dock">
          <div class="todo-dock-header">
            <span>Agent Plan</span>
            <span class="todo-dock-count" style="font-variant-numeric:tabular-nums">${doneCount} of ${s.todos.length}</span>
          </div>
          <div class="todo-progress-track"><span style="width:${pct}%"></span></div>
          <ul class="todo-dock-list">
            ${s.todos.map((t) => `<li class="todo-dock-item ${t.status === 'in_progress' ? 'active' : t.status === 'completed' ? 'done' : ''}">
              <span class="todo-dock-mark">${t.status === 'completed' ? icon('check') : t.status === 'in_progress' ? '<span class="agent-spinner"></span>' : ''}</span>
              <span class="todo-dock-text">${esc(t.content)}</span>
            </li>`).join('')}
          </ul>
        </div>`;
      })()
    : '';

  const permDiffHtml = s.permissionDiff
    ? `<pre class="md-pre diff" style="max-height:170px;overflow:auto;margin-bottom:8px;padding:6px 8px;border:1px solid var(--border);border-radius:8px">${s.permissionDiff.split('\n').map((ln) => {
        const cls = ln.startsWith('+') ? 'add' : ln.startsWith('-') ? 'del' : ln.startsWith('@@') ? 'hunk' : '';
        return `<div class="diff-line-row ${cls}"><span class="diff-line-num"></span><span style="min-width:0">${esc(ln)}</span></div>`;
      }).join('')}</pre>`
    : '';

  const isQuestionPerm = Boolean(
    s.permissionPending &&
    (s.permissionKind === 'question' || (s.permissionOptions || []).length > 0)
  );
  const permOpts = s.permissionOptions || [];
  const questionTitle = (s.permissionDetail || s.permissionText || 'Question').trim();
  // Hide file/shell approval cards in Chat mode, but keep clarification questions interactive so ACP never stalls.
  const permHtml = s.permissionPending && (!isChatMode || isQuestionPerm)
    ? (isQuestionPerm
        ? `<div class="question-dock question-card-ref">
            <div class="question-card-head">
              <span class="question-card-ico">${icon('helpCircle')}</span>
              <span class="question-card-title">${esc(questionTitle)}</span>
              <button type="button" class="icon-button" data-action="perm-reject" title="Skip">${icon('x')}</button>
            </div>
            <div class="question-opt-list">
              ${permOpts.map((o, idx) => `<button type="button" class="question-opt-row" data-action="answer-perm-opt" data-opt="${esc(o.value)}">
                <span class="question-opt-num">${idx + 1}</span>
                <span class="question-opt-label">${esc(o.label)}</span>
              </button>`).join('')}
              <div class="question-other-row">
                <span class="question-opt-num">${permOpts.length + 1}</span>
                <input id="perm-text-input" class="question-other-input" placeholder="Other (write your answer)" value="${esc(localDrafts['perm-text-input'] || '')}" />
                <button type="button" class="btn" style="min-height:26px;margin:0;padding:0 10px;font-size:12px" data-action="perm-reject">Skip</button>
                <button type="button" class="btn primary" style="min-height:26px;margin:0;padding:0 12px;font-size:12px" data-action="answer-perm-text">Submit ↵</button>
              </div>
            </div>
          </div>`
        : `<div class="question-dock approval-card" style="width:min(calc(100% - 48px),var(--chat-content-max-width));margin:8px auto 0;padding:14px 16px">
            <div class="approval-card-head">
              <span class="approval-card-ico">${icon('shieldCheck')}</span>
              <div style="min-width:0;flex:1">
                <div style="font-weight:600;font-size:13.5px;color:var(--text)">${esc(s.permissionText || 'Permission required')}</div>
                ${s.permissionKind ? `<div style="font-size:11.5px;color:var(--muted)">${esc(s.permissionKind)}</div>` : ''}
              </div>
            </div>
            ${s.permissionDetail ? `<div class="permission-detail approval-card-cmd">${esc(s.permissionDetail)}</div>` : ''}
            ${permDiffHtml}
            <div style="display:flex;gap:6px;align-items:center;margin-bottom:10px">
              <input id="perm-text-input" class="control-input" placeholder="Optional clarification or reply..." value="${esc(localDrafts['perm-text-input'] || '')}" style="flex:1;height:30px;border:1px solid var(--border);background:var(--bg);padding:0 10px;font-size:var(--font-size-ui)" />
              <button type="button" class="btn" style="min-height:30px;margin:0;padding:0 12px" data-action="answer-perm-text">Reply</button>
            </div>
            <div style="display:flex;flex-wrap:wrap;gap:8px;justify-content:flex-end">
              <button type="button" class="btn" style="margin:0" data-action="perm-reject">Reject</button>
              ${s.permissionHasAlways ? `<button type="button" class="btn" style="margin:0" data-action="perm-always">Always Allow</button>` : ''}
              <button type="button" class="btn primary" style="margin:0" data-action="perm-once">Allow Once</button>
            </div>
          </div>`)
    : '';

  const chipsHtml = (s.attachments && s.attachments.length) || (!isChatMode && s.diffComments && s.diffComments.length)
    ? `<div style="display:flex;flex-wrap:wrap;gap:6px;padding:8px 12px 0">
        ${(s.attachments || []).map((a) => `<span class="attachment-chip" style="display:inline-flex;align-items:center;gap:6px;padding:3px 8px;border-radius:var(--radius-round);background:var(--raised);border:1px solid var(--border);font-size:var(--font-size-label)">
          ${isChatMode
            ? `<button type="button" class="attachment-chip-open" data-action="preview-attachment" data-path="${esc(a.value)}" title="Preview attached copy (not the live file)"><span>${esc(a.label)}</span> <span class="attachment-copy-tag">copy, not the live file</span></button>`
            : `<span>${esc(a.label)}</span>`}
          <button type="button" style="border:0;background:none;color:var(--faint);cursor:pointer;padding:0" data-action="remove-attachment" data-val="${esc(a.value)}">✕</button>
        </span>`).join('')}
        ${!isChatMode ? (s.diffComments || []).map((dc) => `<span class="comment-chip" style="display:inline-flex;align-items:center;gap:6px;padding:3px 8px;border-radius:var(--radius-round);background:var(--raised);border:1px solid var(--border);font-size:var(--font-size-label)">
          ${esc(dc.label)}
          <button type="button" style="border:0;background:none;color:var(--faint);cursor:pointer;padding:0" data-action="remove-diff-comment" data-target="${esc(dc.value)}">✕</button>
        </span>`).join('') : ''}
      </div>`
    : '';

  const slashList = s.slashCommands || [];
  if (slashSelIdx >= slashList.length) slashSelIdx = Math.max(0, slashList.length - 1);
  const slashPop = s.slashMenuOpen
    ? `<div class="slash-menu" data-pop-key="slashMenu">${slashList.map((c, idx) => `<button type="button" class="slash-item${idx === slashSelIdx ? ' selected' : ''}" data-action="pick-slash" data-val="${esc(c.value)}">
        <span class="slash-name">/${esc(c.label)}</span>
        <span class="slash-hint">${esc(c.description)}</span>
      </button>`).join('')}</div>`
    : '';

  const mentionList = s.mentionFiles || [];
  if (mentionSelIdx >= mentionList.length) mentionSelIdx = Math.max(0, mentionList.length - 1);
  const mentionPop = s.mentionMenuOpen
    ? `<div class="slash-menu" data-pop-key="mentionMenu">${mentionList.map((f, idx) => `<button type="button" class="slash-item${idx === mentionSelIdx ? ' selected' : ''}" data-action="pick-mention" data-val="${esc(f.value)}">
        <span class="slash-name">@${esc(f.label)}</span>
        <span class="slash-hint">${esc(f.description)}</span>
      </button>`).join('') || '<div class="explorer-empty">No matching files</div>'}</div>`
    : '';

function modelBrandIcon(val, label) {
  const s = `${val || ''} ${label || ''}`.toLowerCase();
  if (/gemini|google|gemma/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#60a5fa" d="M8 1c.35 3.65 3.35 6.65 7 7-3.65.35-6.65 3.35-7 7-.35-3.65-3.35-6.65-7-7 3.65-.35 6.65-3.35 7-7Z"/></svg>`;
  }
  if (/claude|anthropic|sonnet|opus|haiku/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><g stroke="#d97757" stroke-width="1.5" stroke-linecap="round"><line x1="8" y1="1.8" x2="8" y2="14.2"/><line x1="1.8" y1="8" x2="14.2" y2="8"/><line x1="3.4" y1="3.4" x2="12.6" y2="12.6"/><line x1="12.6" y1="3.4" x2="3.4" y2="12.6"/></g></svg>`;
  }
  if (/deepseek/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#4d6bfe" d="M2.2 9.2c1.1-3.1 3.7-5 6.9-5 2 0 3.7.8 4.7 2.2-.8.3-1.4.8-1.8 1.5.7.1 1.4.4 2 .9-.9 2.7-3.4 4.4-6.4 4.4-2.4 0-4.4-1.2-5.4-4Z"/><circle cx="10.2" cy="7.6" r=".85" fill="#fff"/></svg>`;
  }
  if (/openai|gpt|codex|\bo[134](?:\b|-)/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="none" stroke="#e5e7eb" stroke-width="1.25" stroke-linejoin="round" d="M8 1.8l2.5 1.4v2.9L8 7.5 5.5 6.1V3.2L8 1.8Zm3.8 2.2l2.5 1.5v2.9l-2.5 1.4-2.5-1.4V5.5l2.5-1.5Zm0 5.8l2.5 1.4-2.5 1.5-2.5-1.5V9.8l2.5-1.4ZM8 8.5l2.5 1.4v2.9L8 14.2l-2.5-1.4V9.9L8 8.5ZM4.2 4l2.5 1.5v2.9L4.2 9.8 1.7 8.4V5.5L4.2 4Zm0 5.8l2.5 1.4v2.9l-2.5 1.4-2.5-1.4v-2.9l2.5-1.4Z"/></svg>`;
  }
  if (/qwen|alibaba|tongyi/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#7c6ff7" d="M8 1.5 13.8 4.8v6.4L8 14.5l-5.8-3.3V4.8L8 1.5Zm0 2.5L4.4 6.1v3.8L8 12l3.6-2.1V6.1L8 4Z"/><circle cx="8" cy="8" r="1.4" fill="#a5b4fc"/></svg>`;
  }
  if (/glm|zhipu|chatglm/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="3" fill="#2563eb"/><path fill="none" stroke="#fff" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" d="M5.2 5.4h5.6l-5.6 5.2h5.6"/></svg>`;
  }
  if (/mimo|xiaomi/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="3.2" fill="#ff6900"/><path fill="#fff" d="M4.5 10.6V5.5h3.9c1 0 1.6.6 1.6 1.6v3.5H8.6V7.3c0-.3-.2-.5-.5-.5H5.9v3.8H4.5Zm6.2 0V5.5H12v5.1h-1.3Z"/></svg>`;
  }
  if (/minimax/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="3.2" fill="#f43f5e"/><path fill="none" stroke="#fff" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" d="M4.2 10.2V6.4l1.9 2.4L8 6.4l1.9 2.4 1.9-2.4v3.8"/></svg>`;
  }
  if (/mistral|codestral|devstral|pixtral/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#f59e0b" d="M2 3h2.4v2.4H2V3Zm9.6 0H14v2.4h-2.4V3ZM2 5.4h4.8v2.4H2V5.4Zm7.2 0H14v2.4H9.2V5.4ZM2 7.8h12v2.4H2V7.8ZM2 10.2h2.4v2.4H2v-2.4Zm4.8 0h2.4v2.4H6.8v-2.4Zm4.8 0H14v2.4h-2.4v-2.4Z"/></svg>`;
  }
  if (/llama|meta/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="none" stroke="#3b82f6" stroke-width="1.5" d="M4.8 10.5c-1.5 0-2.5-1.1-2.5-2.5S3.3 5.5 4.8 5.5c1.7 0 2.5 2.5 3.2 2.5s1.5-2.5 3.2-2.5c1.5 0 2.5 1.1 2.5 2.5s-1 2.5-2.5 2.5c-1.7 0-2.5-2.5-3.2-2.5s-1.5 2.5-3.2 2.5Z"/></svg>`;
  }
  if (/grok|xai|x-ai/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="none" stroke="#f3f4f6" stroke-width="1.6" stroke-linecap="round" d="M3.2 12.8 12.8 3.2M5.5 3.2l7.3 9.6"/></svg>`;
  }
  if (/kimi|moonshot/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#38bdf8" d="M10.8 2.4a5.6 5.6 0 1 0 2.8 8.6A4.5 4.5 0 1 1 10.8 2.4Z"/></svg>`;
  }
  if (/hunyuan|\bhy[0-9]|\bhy-/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#3b82f6" d="M8 1.8C6 4.7 3.8 7 3.8 9.6a4.2 4.2 0 1 0 8.4 0C12.2 7 10 4.7 8 1.8Z"/><path fill="#bfdbfe" d="M8 6.4c-.9 1.3-1.8 2.3-1.8 3.4a1.8 1.8 0 0 0 3.6 0c0-1.1-.9-2.1-1.8-3.4Z"/></svg>`;
  }
  if (/pickle/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="4.5" y="1.8" width="7" height="12.4" rx="3.5" fill="#22c55e" transform="rotate(24 8 8)"/><circle cx="7.4" cy="6.2" r=".8" fill="#86efac"/><circle cx="9.1" cy="9.4" r=".7" fill="#86efac"/></svg>`;
  }
  if (/flint/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#fbbf24" d="M8.7 1.8 3.5 8.8h4l-.6 5.4 5.6-7.2H8.4l.3-5.2Z"/></svg>`;
  }
  if (/iceman/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#67e8f9" d="M8 1.6 13.4 8 8 14.4 2.6 8 8 1.6Z"/><path fill="#cffafe" d="M8 4.4 10.8 8 8 11.6 5.2 8 8 4.4Z"/></svg>`;
  }
  if (/perplexity|sonar/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="none" stroke="#22d3ee" stroke-width="1.3" d="M8 1.8v12.4M2.5 5.2h11v5.6h-11V5.2Zm1.4-3L8 5.2l4.1-3M3.9 13.8 8 10.8l4.1 3"/></svg>`;
  }
  if (/kilo/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="3.2" fill="#facc15"/><path fill="#18181b" d="M5.1 4.4h1.6v3.1l3-3.1h2L8.3 7.9l3.6 3.7h-2.1L6.7 8.4v3.2H5.1V4.4Z"/></svg>`;
  }
  if (/nvidia|nemotron/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="#76b900" d="M2.2 8.2C3.4 5.4 6 3.8 8.9 3.8c2.2 0 4 .9 4.9 2.3-1.1-.4-2.3-.5-3.5-.3-2 .3-3.6 1.5-4.4 3.2.9-.8 2.1-1.3 3.4-1.3 1.7 0 3.2.8 4.1 2.1-1 1.4-2.7 2.4-4.7 2.4-2.9 0-5.4-1.7-6.5-4Z"/></svg>`;
  }
  if (/cohere|command/.test(s)) {
    return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="2" y="3" width="12" height="5" rx="2.5" fill="#f472b6"/><circle cx="5.2" cy="11.2" r="2.2" fill="#fb7185"/></svg>`;
  }
  return `<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="3" y="3" width="10" height="10" rx="2.8" fill="none" stroke="currentColor" stroke-width="1.35" opacity="0.72"/><circle cx="8" cy="8" r="1.8" fill="currentColor" opacity="0.72"/></svg>`;
}

  const modelEffortsMap = (() => {
    try { return JSON.parse(s.modelEffortsJson || '{}') || {}; } catch { return {}; }
  })();
  const modelPop = s.modelPickerOpen
    ? `<div id="model-picker-el" class="agent-menu model-picker-ref" data-pop-key="modelPicker" style="left:0;right:auto;bottom:calc(100% + 8px);top:auto;width:min(340px, calc(100vw - 88px))">
        <div class="model-picker-header">
          <span class="model-picker-heading">Model</span>
          <button type="button" class="model-free-chip${s.freeOnly ? ' active' : ''}" data-action="toggle-free-only">Free</button>
        </div>
        <div style="padding:0 8px 6px">
          <input id="model-query-input" class="control-input" placeholder="Filter models..." value="${esc(s.modelQuery)}" style="width:100%;height:26px;border:1px solid var(--border);background:var(--bg);padding:0 9px;font-size:12px;border-radius:var(--r-sm)" />
        </div>
        <div class="agent-menu-scroll" style="max-height:260px">
          ${(s.models || []).map((m) => {
            const known = Object.prototype.hasOwnProperty.call(modelEffortsMap, m.value)
              ? modelEffortsMap[m.value]
              : (m.selected ? efforts : null);
            const hasEff = Array.isArray(known) && known.length > 0;
            const displayLabel = formatModelDisplayLabel(m.label || m.value);
            return `<button type="button" class="model-ref-row${m.selected ? ' active' : ''}" data-action="select-model" data-val="${esc(m.value)}">
              <span class="model-ref-ico">${modelBrandIcon(m.value, m.label)}</span>
              <span class="model-ref-name">${esc(displayLabel)}${m.selected && hasEff && s.effortLabel ? ` <span class="model-ref-effort">${esc(s.effortLabel)}</span>` : ''}</span>
              ${hasEff ? `<span class="model-ref-chev">${icon('chevronRight')}</span>` : ''}
            </button>`;
          }).join('')}
        </div>
        <div class="model-picker-footer">
          <button type="button" class="model-ref-usage-btn" data-action="switch-right-tab" data-id="4">
            ${icon('barChart')}
            <span>View Usage</span>
            <span class="model-ref-chev">${icon('chevronRight')}</span>
          </button>
        </div>
        <div class="model-effort-submenu" style="display:none"></div>
      </div>`
    : '';

  const worktrees = s.gitWorktrees || [];
  const permMode = s.approvalMode === 'turbo' ? 'turbo' : (s.approvalMode === 'auto' ? 'auto' : 'suggest');
  const permLabel = permMode === 'turbo' ? 'Turbo' : (permMode === 'auto' ? 'Auto' : 'Request Review');
  const localPopHtml = localPop.localMenu
    ? `<div class="agent-menu perm-popover" data-pop-key="localMenu" style="right:0;left:auto;bottom:calc(100% + 8px);top:auto;width:min(340px, calc(100vw - 88px))">
        <div class="perm-popover-head">Local Permissions</div>
        <button type="button" class="perm-row${permMode === 'suggest' ? ' active' : ''}" data-action="set-approval" data-mode="suggest">
          <span class="perm-row-ico">${icon('lock')}</span>
          <span class="perm-row-copy">
            <span class="perm-row-title">Request Review</span>
            <span class="perm-row-desc">Run commands in sandbox; ask before sensitive operations.</span>
          </span>
          ${permMode === 'suggest' ? `<span class="perm-row-check">${icon('check')}</span>` : ''}
        </button>
        <button type="button" class="perm-row${permMode === 'auto' ? ' active' : ''}" data-action="set-approval" data-mode="auto">
          <span class="perm-row-ico">${icon('shield')}</span>
          <span class="perm-row-copy">
            <span class="perm-row-title">Auto</span>
            <span class="perm-row-desc">Automatically decide if commands run.</span>
          </span>
          ${permMode === 'auto' ? `<span class="perm-row-check">${icon('check')}</span>` : ''}
        </button>
        <button type="button" class="perm-row${permMode === 'turbo' ? ' active' : ''}" data-action="set-approval" data-mode="turbo">
          <span class="perm-row-ico">${icon('shieldCheck')}</span>
          <span class="perm-row-copy">
            <span class="perm-row-title">Turbo</span>
            <span class="perm-row-desc">Run all commands without restrictions.</span>
          </span>
          ${permMode === 'turbo' ? `<span class="perm-row-check">${icon('check')}</span>` : ''}
        </button>
      </div>`
    : '';

  const stoppedBannerHtml = s.sessionStoppedBanner
    ? `<div class="stopped-banner">
        ${icon('alertCircle')}
        <span style="flex:1;color:var(--text)">${(s.queueItems && s.queueItems.length) ? `Turn stopped · ${s.queueItems.length} queued prompt(s) paused.` : 'Turn stopped · Resume or edit your prompt below.'}</span>
        <button type="button" class="btn primary" style="min-height:24px;margin:0;padding:0 9px" data-action="resume-last-turn">Resume</button>
        <button type="button" class="icon-button" data-action="dismiss-stopped-banner" title="Dismiss">${icon('x')}</button>
      </div>`
    : '';

  const trimmedComposer = (s.composer || '').trim();
  const isShellCmd = !isChatMode && trimmedComposer.startsWith('!');
  const contextPopHtml = !isChatMode && localPop.contextMenu
    ? `<div class="header-menu context-popover" data-pop-key="contextMenu">
        <div class="header-menu-label">Context Window (${s.contextPercent || 0}%)</div>
        <div style="padding:4px 8px 8px">
          <div class="quota-progress" style="margin-bottom:6px"><span style="width:${Math.min(100, Math.max(0, s.contextPercent || 0))}%"></span></div>
          <div style="font-size:var(--font-size-label);color:var(--muted)">${esc(s.contextSummary || '')}</div>
          ${s.tokensLabel ? `<div style="font-size:var(--font-size-caption);color:var(--faint);margin-top:4px">${esc(s.tokensLabel)}</div>` : ''}
        </div>
        <div class="header-menu-sep"></div>
        <button type="button" class="header-menu-item" data-action="compact-context">${icon('sparkles')} <span>Compact context now</span></button>
        <button type="button" class="header-menu-item" data-action="switch-right-tab" data-id="4">${icon('barChart')} <span>Open Usage & Quota tab</span></button>
      </div>`
    : '';

  const slot = document.getElementById('composer-slot');
  if (!slot) return;
  if (!document.getElementById('composer-box-el')) {
    slot.innerHTML = `<div id="composer-todos-slot"></div>
    <div id="composer-perm-slot"></div>
    <div id="composer-stopped-slot"></div>
    <div class="composer">
      <div id="composer-pops-slot"></div>
      <div id="composer-persistent-slot"></div>
      <div id="composer-queue-slot"></div>
      <div id="composer-box-el" class="composer-box">
        <div id="composer-chips-slot"></div>
        <div id="composer-shell-pill-slot"></div>
        <textarea id="composer-input" rows="2" placeholder="${isChatMode ? 'Message Wiggle... (Enter sends, Shift+Enter for a new line)' : 'Ask Wiggle anything... (@ file, / command, ! shell, Shift+Enter newline)'}"></textarea>
        <div class="composer-row">
          <div class="composer-context">
            <div id="composer-agent-slot" class="composer-context-agent"></div>
            <div id="composer-workspace-slot" class="composer-context-workspace">
              <div id="composer-local-slot" class="composer-menu" style="position:relative"></div>
              <div id="composer-ring-slot" style="position:relative">
                <button id="composer-ring-btn" type="button" class="context-ring-btn" style="border:0;background:transparent;cursor:pointer;padding:0" data-action="toggle-context-menu">${renderContextRingSvg(0)}</button>
                <div id="composer-ring-pop-slot"></div>
              </div>
              <div id="composer-mic-slot"></div>
              <div id="composer-submit-slot"></div>
            </div>
          </div>
        </div>
      </div>
    </div>`;
  }

  patchRegion('composer-todos-slot', todosHtml);
  const permSlot = document.getElementById('composer-perm-slot');
  const hadPerm = Boolean(permSlot && permSlot.innerHTML);
  if (patchRegion('composer-perm-slot', permHtml) && permHtml && !hadPerm) {
    triggerAnim(permSlot.firstElementChild, 'anim-pop-enter', 440);
  }
  const stopSlot = document.getElementById('composer-stopped-slot');
  const hadStop = Boolean(stopSlot && stopSlot.innerHTML);
  if (patchRegion('composer-stopped-slot', stoppedBannerHtml) && stoppedBannerHtml && !hadStop) {
    triggerAnim(stopSlot.firstElementChild, 'anim-pop-enter', 440);
  }
  patchRegion('composer-suggested-slot', suggested);
  patchRegion('composer-pops-slot', `${slashPop}${mentionPop}`);
  const persistentHudHtml = (s.persistentActive || s.persistentResumeAvailable) ? `<div class="persistent-hud" data-status="${esc(s.persistentStatus || 'idle')}">
    <div class="persistent-hud-left">
      <span class="persistent-hud-beacon"></span>
      <span class="persistent-hud-title">Persistent${s.persistentCycle > 0 ? ` · Cycle ${s.persistentCycle}` : ''}</span>
      ${s.persistentPhase ? `<span class="persistent-hud-phase">${esc(s.persistentPhase)}</span>` : ''}
      ${s.persistentElapsedLabel ? `<span class="persistent-hud-meta">${esc(s.persistentElapsedLabel)} / ${esc(s.persistentHorizonLabel || '48h')}</span>` : ''}
      ${s.persistentScore > 0 ? `<span class="persistent-hud-score">Audit ${s.persistentScore}/100</span>` : ''}
      ${s.persistentResumeAvailable && !s.persistentActive ? '<span class="persistent-hud-meta">Saved run found on disk</span>' : ''}
    </div>
    <div class="persistent-hud-actions">
      ${s.persistentResumeAvailable && !s.persistentActive
        ? `<button type="button" class="btn primary" style="min-height:22px;margin:0;padding:0 9px;font-size:11px" data-action="persistent-resume">Resume</button>`
        : `<button type="button" class="btn" style="min-height:22px;margin:0;padding:0 9px;font-size:11px" data-action="persistent-pause-toggle">${s.persistentStatus === 'paused' ? 'Resume' : 'Pause'}</button>
           <button type="button" class="btn" style="min-height:22px;margin:0;padding:0 9px;font-size:11px" data-action="persistent-stop">Stop</button>`}
      <button type="button" class="btn" style="min-height:22px;margin:0;padding:0 9px;font-size:11px" data-action="persistent-open-ledger" title="Inspect .wiggle/persistent ledger">Ledger</button>
    </div>
  </div>` : '';
  const persSlot = document.getElementById('composer-persistent-slot');
  const hadPers = Boolean(persSlot && persSlot.innerHTML);
  if (patchRegion('composer-persistent-slot', persistentHudHtml) && persistentHudHtml && !hadPers) {
    triggerAnim(persSlot.firstElementChild, 'anim-pop-enter', 240);
  }
  patchRegion('composer-queue-slot', (s.queueItems && s.queueItems.length) ? `<div class="queue-dock">
    ${s.queueItems.map((q, idx) => `<div class="composer-redirect">
      ${icon('clock')}
      <span class="composer-redirect-text">#${idx + 1}: ${esc(q.text)}</span>
      <button type="button" class="btn" style="min-height:22px;margin:0;padding:0 8px" data-action="promote-queue" data-idx="${q.index}">Run next</button>
      <button type="button" class="btn" style="min-height:22px;margin:0;padding:0 8px" data-action="remove-queue" data-idx="${q.index}">Remove</button>
    </div>`).join('')}
  </div>` : '');

  const boxEl = document.getElementById('composer-box-el');
  if (boxEl) {
    boxEl.classList.toggle('shell-mode', isShellCmd);
    boxEl.classList.toggle('persistent-mode', (s.modeId || 'build') === 'persistent');
  }
  patchRegion('composer-chips-slot', chipsHtml);
  patchRegion('composer-shell-pill-slot', isShellCmd ? `<div style="padding:6px 12px 0"><span class="shell-mode-pill">${icon('terminal')} ConPTY shell command (!)</span></div>` : '');

  const inp = document.getElementById('composer-input');
  const nextComposer = s.composer || '';
  if (inp) {
    const targetPlaceholder = isChatMode
      ? 'Message Wiggle... (Enter sends, Shift+Enter for a new line)'
      : 'Ask Wiggle anything... (@ file, / command, ! shell, Shift+Enter newline)';
    if (inp.getAttribute('placeholder') !== targetPlaceholder) {
      inp.setAttribute('placeholder', targetPlaceholder);
    }
    const clearedByRust = nextComposer === '' && lastSyncedComposer !== '';
    if ((inp !== document.activeElement || clearedByRust) && inp.value !== nextComposer) {
      inp.value = nextComposer;
    }
    autoResizeComposer(inp);
  }
  lastSyncedComposer = nextComposer;

  const activeModelObj = (s.models || []).find((m) => m.selected) || {};
  const activeModelId = activeModelObj.value || '';
  const isKiloChat = activeModelId
    ? isKiloModelId(activeModelId)
    : (String(s.activeProvider || '').toLowerCase() === 'kilo' || /kilo.*free/i.test(s.engineInfo || ''));
  const chatModeBadgeHtml = isKiloChat
    ? `<span class="chat-mode-badge" title="Fast Chat via Kilo AI Gateway · Free models reset hourly (200 req/hr per IP)"><span class="chat-mode-badge-dot"></span>Fast Chat · Hourly Free</span>`
    : `<span class="chat-mode-badge is-light-mode" title="Fast Chat Light Mode · Conversational assistant without coding ceremony"><span class="chat-mode-badge-dot"></span>Fast Chat · Light Mode</span>`;
  const activeModelDisplay = formatModelDisplayLabel(s.modelLabel || activeModelObj.label || activeModelObj.value || '');
  const activeModelHasEff = (() => {
    const known = Object.prototype.hasOwnProperty.call(modelEffortsMap, activeModelObj.value || '')
      ? modelEffortsMap[activeModelObj.value || '']
      : efforts;
    return Array.isArray(known) && known.length > 0;
  })();
  const chatEffortStops = [
    { value: 'minimal', label: 'Instant', color: 'var(--text)' },
    { value: 'low', label: 'Balanced', color: '#7dd3fc' },
    { value: 'high', label: 'High', color: '#c4b5fd' },
    { value: 'max', label: 'Max', color: '#a78bfa' },
  ];
  const curEffortLow = String(s.effortLabel || 'Instant').toLowerCase();
  const activeStopIdx = Math.max(
    0,
    chatEffortStops.findIndex((st) => st.label.toLowerCase() === curEffortLow || st.value === curEffortLow)
  );
  const activeStop = chatEffortStops[activeStopIdx] || chatEffortStops[0];
  const activeRatio = activeStopIdx / (chatEffortStops.length - 1);
  const thumbLeft = `calc(19px + (100% - 38px) * ${activeRatio.toFixed(4)})`;
  const chatEffortPop = isChatMode && localPop.effortMenu
    ? `<div class="chat-effort-popover" data-pop-key="effortMenu">
        <div class="chat-effort-head">
          <span class="chat-effort-title" style="color:${activeStop.color}">${esc(activeStop.label)}</span>
        </div>
        <div class="chat-effort-track" role="radiogroup" aria-label="Effort level">
          <div class="chat-effort-fill" style="width:${activeStopIdx === 0 ? '0px' : thumbLeft}"></div>
          ${chatEffortStops.map((st, idx) => {
            const ratio = idx / (chatEffortStops.length - 1);
            const stopLeft = `calc(19px + (100% - 38px) * ${ratio.toFixed(4)})`;
            const isSel = idx === activeStopIdx;
            return `<button type="button" class="chat-effort-stop${isSel ? ' is-active' : ''}" role="radio" aria-checked="${isSel ? 'true' : 'false'}" style="left:${stopLeft}" data-action="select-effort" data-val="${esc(st.value)}" title="${esc(st.label)}">
              <span class="chat-effort-dot"></span>
            </button>`;
          }).join('')}
          <span class="chat-effort-thumb" style="left:${thumbLeft}" aria-hidden="true"></span>
        </div>
        <div class="chat-effort-labels">
          ${chatEffortStops.map((st, idx) => `<button type="button" class="chat-effort-lbl${idx === activeStopIdx ? ' is-active' : ''}" data-action="select-effort" data-val="${esc(st.value)}">${esc(st.label)}</button>`).join('')}
        </div>
      </div>`
    : '';
  patchRegion('composer-agent-slot', `<button type="button" class="icon-button" data-action="pick-attachment" title="Attach file or image">${icon('paperclip')}</button>
    ${isChatMode
      ? `${chatModeBadgeHtml}
    <div class="context-group chat-effort-anchor">
      <button type="button" class="agent-trigger" data-action="toggle-effort-menu" title="Select effort level">
        <span class="agent-name">${esc(s.effortLabel || 'Instant')}</span>
        ${icon('chevronDown')}
      </button>
      ${chatEffortPop}
    </div>`
      : `<div class="mode-pills">
      ${modes.map((m) => `<button type="button" class="mode-pill${(s.modeId || 'build') === m.value ? ' active' : ''}" data-action="select-mode" data-val="${esc(m.value)}">${esc(m.label)}</button>`).join('')}
    </div>
    <div class="context-group" style="position:relative">
      <button type="button" class="agent-trigger" data-action="toggle-model-picker">
        <span class="model-ref-ico">${modelBrandIcon(activeModelObj.value || '', s.modelLabel || '')}</span>
        <span class="agent-name">${esc(activeModelDisplay)}${activeModelHasEff && s.effortLabel ? ` <span class="model-ref-effort">${esc(s.effortLabel)}</span>` : ''}</span>
        ${icon('chevronDown')}
      </button>
      ${modelPop}
    </div>`}`);
  if (isChatMode && localPop.effortMenu) {
    wireChatEffortSlider(document.querySelector('.chat-effort-popover'));
  }
  if (!isChatMode && s.modelPickerOpen) {
    wireModelPickerHover(document.getElementById('model-picker-el'));
  }

  patchRegion('composer-local-slot', isChatMode ? '' : `<button type="button" class="picker-trigger" data-action="toggle-local-menu">
      ${permMode === 'turbo' ? icon('shieldCheck') : (permMode === 'auto' ? icon('shield') : icon('lock'))}
      <span>${esc(permLabel)}</span>
      ${icon('chevronDown')}
    </button>
    ${localPopHtml}`);

  const ringSlot = document.getElementById('composer-ring-slot');
  if (ringSlot) {
    ringSlot.style.display = isChatMode ? 'none' : '';
  }
  const ringBtn = document.getElementById('composer-ring-btn');
  if (ringBtn) {
    const pct = Math.min(100, Math.max(0, Number(s.contextPercent) || 0));
    const titleStr = s.contextSummary || '0% context used';
    if (ringBtn.getAttribute('title') !== titleStr) ringBtn.setAttribute('title', titleStr);
    const ariaStr = `Context usage ${pct}%`;
    if (ringBtn.getAttribute('aria-label') !== ariaStr) ringBtn.setAttribute('aria-label', ariaStr);
    const circles = ringBtn.querySelectorAll('circle');
    if (circles.length >= 2) {
      const c = 2 * Math.PI * 7;
      const offset = (c * (1 - pct / 100)).toFixed(2);
      const stroke = pct >= 85 ? 'var(--danger)' : pct >= 70 ? 'var(--warning)' : 'var(--muted)';
      if (circles[1].getAttribute('stroke-dashoffset') !== offset) circles[1].setAttribute('stroke-dashoffset', offset);
      if (circles[1].getAttribute('stroke') !== stroke) circles[1].setAttribute('stroke', stroke);
    }
  }
  patchRegion('composer-ring-pop-slot', contextPopHtml);

  patchRegion('composer-mic-slot', `<button type="button" class="icon-button dictation-trigger" aria-pressed="${s.isDictating ? 'true' : 'false'}" data-action="dictate" title="Dictate voice">${icon('mic')}</button>`);

  patchRegion('composer-submit-slot', s.isBusy
    ? `<div style="display:inline-flex;align-items:center;gap:4px">
        ${trimmedComposer && s.supportsSteering ? `<button type="button" class="btn" style="min-height:28px;margin:0;padding:0 8px;font-size:var(--font-size-caption)" data-action="steer-turn" title="Steer active turn mid-stream">Steer</button>` : ''}
        ${trimmedComposer ? `<button type="button" class="btn" style="min-height:28px;margin:0;padding:0 8px;font-size:var(--font-size-caption)" data-action="send-composer" title="Queue after active turn (Enter)">Queue</button>` : ''}
        <button type="button" class="stop" data-action="cancel-turn" title="Stop turn">${icon('square')}</button>
      </div>`
    : `<button type="button" class="btn send-key${trimmedComposer ? ' ready' : ''}" data-action="send-composer" title="Send (Enter)">${icon('arrowUp')}</button>`);
}

function patchHomeHero(s) {
  const { hm, meridiem, period } = getHubClockInfo();
  const isChatMode = (s.codeChatMode ?? 0) === 1;
  const greetingHtml = isChatMode
    ? `Good ${period} — ready to chat &amp; explore`
    : `Good ${period} — ready to build in <strong>${esc(s.workspace || 'your workspace')}</strong>`;
  patchRegion('home-hero-slot', `<div class="studio-hub-header">
      <div class="studio-hub-clock-row">
        <span id="studio-clock-hm" class="studio-hub-clock">${hm}</span>
        <span id="studio-clock-ampm" class="studio-hub-meridiem">${meridiem}</span>
      </div>
      <p class="studio-hub-greeting">${greetingHtml}</p>
    </div>`);
}

function updateComposerStatusSlot(_s) {
  const wrap = document.getElementById('composer-status-slot');
  const left = document.getElementById('composer-status-left');
  const right = document.getElementById('composer-status-right');
  if (composerHintText) {
    if (left) left.textContent = composerHintText;
    if (right) right.textContent = '';
    if (wrap) {
      wrap.classList.add('is-hint');
      wrap.style.display = 'flex';
    }
    return;
  }
  if (left) left.textContent = '';
  if (right) right.textContent = '';
  if (wrap) {
    wrap.classList.remove('is-hint');
    wrap.style.display = 'none';
  }
}

function patchThreadRibbon(s) {
  const ribbonSlot = document.getElementById('thread-ribbon-slot');
  if (!ribbonSlot) return;
  // Top tab bar removed per user request.
  if (ribbonSlot.innerHTML !== '') ribbonSlot.innerHTML = '';
  return;
  const openTabs = s.openTabs || [];
  const nextIds = new Set(openTabs.map((t) => String(t.sessionId)));
  const prevRibbon = ribbonSlot.querySelector('.studio-thread-ribbon');
  if (prevRibbon) {
    captureFlipGroup('ribbon', prevRibbon, '.studio-tab-chip', (el) => el.getAttribute('data-id'));
    for (const chip of prevRibbon.querySelectorAll('.studio-tab-chip[data-id]')) {
      const id = chip.getAttribute('data-id');
      if (id && !nextIds.has(id)) {
        spawnExitGhost(chip, 'tab-chip');
      }
    }
  }
  if (openTabs.length <= 1) {
    if (ribbonSlot.innerHTML !== '') ribbonSlot.innerHTML = '';
    return;
  }
  patchRegion('thread-ribbon-slot', `<div class="studio-thread-ribbon">
    ${openTabs.map((t) => `<div class="studio-tab-chip${t.active ? ' active' : ''}" data-action="select-tab" data-id="${t.sessionId}">
      ${t.running ? '<span class="threads-row-dot running"></span>' : t.hasBranch ? icon('gitFork') : icon('messageSquare')}
      <span style="min-width:0;overflow:hidden;text-overflow:ellipsis">${esc(t.title || 'Thread')}</span>
      <span class="studio-tab-close" role="button" tabindex="-1" data-action="close-tab" data-id="${t.sessionId}" title="Close thread">${icon('x')}</span>
    </div>`).join('')}
    <button type="button" class="icon-button quiet" style="width:24px;height:24px" data-action="new-tab" title="New thread tab">${icon('plus')}</button>
  </div>`);
  const nextRibbon = ribbonSlot.querySelector('.studio-thread-ribbon');
  if (nextRibbon) {
    playFlipGroup('ribbon', nextRibbon, '.studio-tab-chip', (el) => el.getAttribute('data-id'));
  }
}

function patchChatPane(s, { animateNewMsgs = false } = {}) {
  const slot = document.getElementById('chat-pane-slot');
  if (!slot) return;
  const isHome = !s.items || s.items.length === 0;
  const freshToggle = (Date.now() - recentToggleAt) < 420 ? recentToggleKey : '';

  if (isHome) {
    if (document.getElementById('transcript-messages') || !document.getElementById('home-hero-slot')) {
      slot.innerHTML = `<div class="studio-home">
        <div class="studio-home-inner">
          <div id="home-hero-slot"></div>
          <div class="studio-composer-dock">
            <div id="composer-slot"></div>
            <div id="composer-status-slot" class="composer-status-bar">
              <span id="composer-status-left" style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap"></span>
              <span id="composer-status-right" style="flex-shrink:0"></span>
            </div>
          </div>
          <div id="composer-suggested-slot"></div>
        </div>
      </div>`;
    }
    patchHomeHero(s);
    patchComposerSection(s, true);
    updateComposerStatusSlot(s);
    return;
  }

  if (!document.getElementById('transcript-messages')) {
    slot.innerHTML = `<div class="threadview" style="display:flex;flex:1;flex-direction:column;min-height:0">
        <div class="thread-transcript">
          <div id="transcript-messages" class="messages"></div>
        </div>
        <div id="scroll-bottom-slot"></div>
        <div id="followup-chips-slot"></div>
        <div class="studio-composer-dock" style="padding-bottom:10px">
          <div id="composer-slot"></div>
          <div id="composer-status-slot" class="composer-status-bar">
            <span id="composer-status-left" style="overflow:hidden;text-overflow:ellipsis;white-space:nowrap"></span>
            <span id="composer-status-right" style="flex-shrink:0"></span>
          </div>
        </div>
      </div>`;
  }

  patchThreadRibbon(s);

  const isChatMode = (s.codeChatMode ?? 0) === 1;
  let chatArtifacts = [];
  let chatSources = [];
  if (isChatMode) {
    const rawArts = s.chatArtifactsJson || '[]';
    if (rawArts !== lastArtifactsRaw) {
      lastArtifactsRaw = rawArts;
      try {
        const parsed = JSON.parse(rawArts);
        cachedChatArtifacts = Array.isArray(parsed) ? parsed : [];
      } catch { cachedChatArtifacts = []; }
    }
    const rawSrcs = s.chatSourcesJson || '[]';
    if (rawSrcs !== lastSourcesRaw) {
      lastSourcesRaw = rawSrcs;
      try {
        const parsed = JSON.parse(rawSrcs);
        cachedChatSources = Array.isArray(parsed) ? parsed : [];
      } catch { cachedChatSources = []; }
    }
    chatArtifacts = cachedChatArtifacts;
    chatSources = cachedChatSources;
  }
  const blocks = renderTranscriptBlocks(s.items, {
    diffComments: s.diffComments,
    diffCommentTarget: s.diffCommentTarget,
    diffCommentDraft: s.diffCommentDraft,
    diffSplitView: s.diffSplitView,
    recentToggleKey: freshToggle,
    elapsedLabel: s.elapsedLabel || '',
    isBusy: Boolean(s.isBusy),
    isChatMode,
    chatArtifacts,
    chatSources,
  });
  const msgContainer = document.getElementById('transcript-messages');
  const hadMessagesBefore = Boolean(msgContainer && msgContainer.children.length > 0);
  patchTranscriptBlocks(msgContainer, blocks, Boolean(s.isBusy), Boolean((animateNewMsgs && hadMessagesBefore) || s.isBusy));

  const scrollBottomHtml = !transcriptPinnedBottom
    ? `<div class="scroll-bottom-anchor"><button type="button" class="scroll-bottom-btn" data-action="scroll-bottom" title="Jump to latest">${icon('chevronDown')}</button></div>`
    : '';
  patchRegion('scroll-bottom-slot', scrollBottomHtml);

  const hadErr = Boolean(s.lastError) || (s.items || []).some((it) => it.failed);
  const followupsHtml = !s.isBusy ? renderFollowUpChips(s.followups, isChatMode, hadErr) : '';
  patchRegion('followup-chips-slot', followupsHtml);

  patchComposerSection(s, false);
  updateComposerStatusSlot(s);
}

function patchExplorerHead(s) {
  if (!s.auxOpen || s.settingsOpen) return;
  const metaMap = {
    0: { label: 'Browser', icon: 'globe' },
    1: { label: 'Files', icon: 'files' },
    2: { label: 'Terminal', icon: 'terminal' },
    3: { label: 'Changes', icon: 'fileDiff' },
    4: { label: 'Usage', icon: 'barChart' },
    5: { label: 'Skills', icon: 'bookOpen' },
    6: { label: 'Tools', icon: 'layoutGrid' },
    7: { label: 'Artifacts', icon: 'fileText' },
  };
  const isChatMode = (s.codeChatMode ?? 0) === 1;
  const activeMeta = metaMap[s.rightTab] || metaMap[6];
  const pills = [
    { id: 0, lbl: 'Web' },
    { id: 7, lbl: 'Artifacts' },
    { id: 1, lbl: 'Files' },
    { id: 2, lbl: 'Term' },
    { id: 3, lbl: (s.changedFiles || []).length ? `Diff (${s.changedFiles.length})` : 'Diff' },
    { id: 4, lbl: 'Usage' },
    { id: 5, lbl: 'Skills' },
  ].filter((p) => !isChatMode || ![1, 2, 3, 5].includes(p.id));
  patchRegion('explorer-head-slot', `<div class="explorer-head-title">
      ${icon(activeMeta.icon)}
      <span>${esc(activeMeta.label)}</span>
    </div>
    <div class="explorer-head-actions">
      <div class="explorer-head-tabs">
        ${pills.map((p) => `<button type="button" class="explorer-head-pill${s.rightTab === p.id ? ' is-active' : ''}" data-action="switch-right-tab" data-id="${p.id}">${esc(p.lbl)}</button>`).join('')}
      </div>
      <button type="button" class="icon-button quiet" style="width:24px;height:24px;flex-shrink:0" data-action="toggle-aux" title="Collapse workbench (Ctrl+\\)">${icon('x')}</button>
    </div>`);
}

function collectOpenPops(s) {
  return {
    threadMenu: Boolean(localPop.threadMenu),
    manageMenu: Boolean(localPop.manageMenu),
    bellMenu: Boolean(localPop.bellMenu),
    accountMenu: Boolean(localPop.accountMenu),
    slashMenu: Boolean(s.slashMenuOpen && !s.settingsOpen),
    mentionMenu: Boolean(s.mentionMenuOpen && !s.settingsOpen),
    modelPicker: Boolean(s.modelPickerOpen && !s.settingsOpen),
    effortMenu: Boolean(localPop.effortMenu && !s.settingsOpen),
    localMenu: Boolean(localPop.localMenu && !s.settingsOpen),
    contextMenu: Boolean(localPop.contextMenu && !s.settingsOpen),
    homeBranchMenu: Boolean(localPop.homeBranchMenu && !s.settingsOpen && (!s.items || !s.items.length)),
  };
}

function captureClosingPopGhosts(nextPops) {
  for (const [key, isOpen] of Object.entries(nextPops)) {
    const wasOpen = Boolean(prevPopMap.get(key));
    if (wasOpen && !isOpen) {
      const el = document.querySelector(`#root [data-pop-key="${key}"]`);
      if (el) spawnExitGhost(el, 'popover');
    }
  }
}

function wireChatEffortSlider(popEl) {
  if (!popEl) return;
  const track = popEl.querySelector('.chat-effort-track');
  if (!track || track.dataset.sliderWired === '1') return;
  track.dataset.sliderWired = '1';

  const stops = [
    { value: 'minimal', label: 'Instant', color: 'var(--text)' },
    { value: 'low', label: 'Balanced', color: '#7dd3fc' },
    { value: 'high', label: 'High', color: '#c4b5fd' },
    { value: 'max', label: 'Max', color: '#a78bfa' },
  ];
  const fill = track.querySelector('.chat-effort-fill');
  const thumb = track.querySelector('.chat-effort-thumb');
  const title = popEl.querySelector('.chat-effort-title');
  const stopBtns = Array.from(track.querySelectorAll('.chat-effort-stop'));
  const lblBtns = Array.from(popEl.querySelectorAll('.chat-effort-lbl'));

  const curEffLow = String(currentState?.effortLabel || 'Instant').toLowerCase();
  let lastIdx = Math.max(0, stops.findIndex((st) => st.label.toLowerCase() === curEffLow || st.value === curEffLow));
  let dragging = false;

  const TRACK_INSET = 19;
  const ratioFromClientX = (clientX) => {
    const rect = track.getBoundingClientRect();
    const usable = Math.max(1, rect.width - TRACK_INSET * 2);
    return Math.max(0, Math.min(1, (clientX - rect.left - TRACK_INSET) / usable));
  };
  const stopFromClientX = (clientX) => Math.round(ratioFromClientX(clientX) * (stops.length - 1));

  const previewIdx = (idx, ratioOverride) => {
    const st = stops[idx] || stops[0];
    const ratio = ratioOverride != null
      ? Math.max(0, Math.min(1, ratioOverride))
      : (idx / (stops.length - 1));
    const pos = `calc(${TRACK_INSET}px + (100% - ${TRACK_INSET * 2}px) * ${ratio.toFixed(4)})`;
    if (fill) fill.style.width = ratio === 0 ? '0px' : pos;
    if (thumb) thumb.style.left = pos;
    if (title) {
      title.textContent = st.label;
      title.style.color = st.color;
    }
    stopBtns.forEach((b, i) => {
      const active = i === idx;
      b.classList.toggle('is-active', active);
      b.setAttribute('aria-checked', active ? 'true' : 'false');
    });
    lblBtns.forEach((b, i) => b.classList.toggle('is-active', i === idx));
  };

  const commitIdx = (idx) => {
    const st = stops[idx] || stops[0];
    previewIdx(idx, null);
    if (idx !== lastIdx) {
      lastIdx = idx;
      callRust('select_effort', [st.value]);
    }
  };

  track.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 && e.pointerType === 'mouse') return;
    e.preventDefault();
    e.stopPropagation();
    dragging = true;
    track.classList.add('is-dragging');
    try { track.setPointerCapture(e.pointerId); } catch {}
    const ratio = ratioFromClientX(e.clientX);
    previewIdx(Math.round(ratio * (stops.length - 1)), ratio);
  });

  track.addEventListener('pointermove', (e) => {
    if (!dragging) return;
    const ratio = ratioFromClientX(e.clientX);
    previewIdx(Math.round(ratio * (stops.length - 1)), ratio);
  });

  const finishDrag = (e) => {
    if (!dragging) return;
    dragging = false;
    track.classList.remove('is-dragging');
    try { track.releasePointerCapture(e.pointerId); } catch {}
    commitIdx(stopFromClientX(e.clientX));
  };

  const cancelDrag = (e) => {
    if (!dragging) return;
    dragging = false;
    track.classList.remove('is-dragging');
    try { track.releasePointerCapture(e.pointerId); } catch {}
    // Revert preview on pointercancel rather than committing a bogus position.
    previewIdx(lastIdx, null);
  };

  track.addEventListener('pointerup', finishDrag);
  track.addEventListener('pointercancel', cancelDrag);
  track.addEventListener('click', (e) => e.stopPropagation());
}

function wireModelPickerHover(pickerEl) {
  if (!pickerEl || pickerEl._hoverWired) return;
  pickerEl._hoverWired = true;
  const sub = pickerEl.querySelector('.model-effort-submenu');
  if (!sub) return;

  let hideTimer = null;
  const clearHide = () => {
    if (hideTimer) {
      clearTimeout(hideTimer);
      hideTimer = null;
    }
  };
  const hideSub = () => {
    clearHide();
    hideTimer = setTimeout(() => {
      if (!sub.isConnected) return;
      sub.style.display = 'none';
      sub.dataset.targetModel = '';
    }, 140);
  };
  const showSubForRow = (row) => {
    clearHide();
    const rowVal = row.getAttribute('data-val') || '';
    if (!rowVal) return;
    let map = {};
    try { map = JSON.parse(currentState?.modelEffortsJson || '{}') || {}; } catch { map = {}; }
    const activeModel = (currentState?.models || []).find((m) => m.selected)?.value || '';
    const activeEfforts = currentState?.efforts || [];
    const rowEfforts = Object.prototype.hasOwnProperty.call(map, rowVal)
      ? map[rowVal]
      : (rowVal === activeModel ? activeEfforts : null);
    if (!Array.isArray(rowEfforts) || rowEfforts.length === 0) {
      sub.style.display = 'none';
      sub.dataset.targetModel = '';
      return;
    }
    const activeEffVal = (activeEfforts.find((e) => e.selected) || {}).value || '';
    const sameModelOpen = sub.dataset.targetModel === rowVal && sub.style.display !== 'none';
    if (!sameModelOpen) {
      sub.dataset.targetModel = rowVal;
      sub.innerHTML = `<div class="model-picker-heading" style="padding:6px 10px 4px">Thinking effort</div>` +
        rowEfforts.map((ef) => {
          const isSelected = rowVal === activeModel && (ef.selected || ef.value === activeEffVal);
          return `<button type="button" class="model-ref-row${isSelected ? ' active' : ''}" data-action="select-effort" data-val="${esc(ef.value)}">
            <span class="model-ref-name">${esc(ef.label)}</span>
            ${isSelected ? `<span class="model-ref-check">${icon('check')}</span>` : ''}
          </button>`;
        }).join('');
    }
    const rowRect = row.getBoundingClientRect();
    const popRect = pickerEl.getBoundingClientRect();
    const topOffset = Math.max(8, Math.min(rowRect.top - popRect.top, Math.max(8, popRect.height - 140)));
    sub.style.top = `${topOffset}px`;
    sub.style.bottom = 'auto';
    if (sub.style.display === 'none') {
      sub.style.display = '';
      playEnterMorph(sub, 'popover');
    }
  };

  pickerEl.addEventListener('mouseover', (e) => {
    if (e.target.closest('.model-effort-submenu')) {
      clearHide();
      return;
    }
    const row = e.target.closest('.model-ref-row[data-action="select-model"]');
    if (row && pickerEl.contains(row)) {
      showSubForRow(row);
    } else {
      hideSub();
    }
  });
  pickerEl.addEventListener('focusin', (e) => {
    const row = e.target.closest('.model-ref-row[data-action="select-model"]');
    if (row && pickerEl.contains(row)) {
      showSubForRow(row);
    }
  });
  pickerEl.addEventListener('mouseout', (e) => {
    const to = e.relatedTarget;
    if (to && pickerEl.contains(to)) {
      if (to.closest('.model-effort-submenu') || to.closest('.model-ref-row[data-action="select-model"]')) {
        return;
      }
    }
    hideSub();
  });
  pickerEl.addEventListener('mouseleave', hideSub);
}

function animateOpenedPops(nextPops) {
  for (const [key, isOpen] of Object.entries(nextPops)) {
    const wasOpen = Boolean(prevPopMap.get(key));
    if (!wasOpen && isOpen) {
      const el = document.querySelector(`#root [data-pop-key="${key}"]`);
      if (el) {
        applyOriginToMenu(el);
        playEnterMorph(el, 'popover');
        staggerReveal(
          el,
          '.header-menu-item, .agent-option, .effort-option, .slash-item, .mention-item, .picker-option',
          16,
          8
        );
      }
    }
    prevPopMap.set(key, isOpen);
  }
}

function choreographHomeHub() {
  const home = document.querySelector('.studio-home-inner');
  if (!home) return;
  staggerReveal(
    home,
    '.studio-hub-clock-row, .studio-hub-greeting, .studio-composer-dock, .studio-intent-pill, .studio-recent-row',
    26,
    10
  );
}

function syncPaneResizeHandle() {
  const panes = document.querySelector('.studio-panes');
  const handle = panes ? panes.querySelector(':scope > .pane-resize-handle') : null;
  const explorer = document.getElementById('right-explorer-el');
  if (!panes || !handle) return;
  if (!explorer || explorer.classList.contains('collapsed')) {
    handle.style.display = 'none';
    return;
  }
  const pRect = panes.getBoundingClientRect();
  const eRect = explorer.getBoundingClientRect();
  if (pRect.width <= 0 || eRect.width <= 0) {
    handle.style.display = 'none';
    return;
  }
  handle.style.display = '';
  handle.style.left = `${eRect.left - pRect.left - 11}px`;
}

function syncMorphIndicators(animate = true) {
  syncPaneResizeHandle();
  morphPillGroup('dock-top', document.querySelector('[data-morph-group="dock-top"]'), document.querySelector('[data-morph-group="dock-top"] .studio-dock-btn.is-active'), animate);
  morphPillGroup('topbar-mode', document.querySelector('#tb-controls-slot .mode-pills'), document.querySelector('#tb-controls-slot .mode-pill.active'), animate);
  morphPillGroup('composer-mode', document.querySelector('#composer-agent-slot .mode-pills'), document.querySelector('#composer-agent-slot .mode-pill.active'), animate);
  morphPillGroup('explorer-pills', document.querySelector('#explorer-head-slot .explorer-head-tabs'), document.querySelector('#explorer-head-slot .explorer-head-pill.is-active'), animate);
  morphPillGroup('thread-ribbon', document.querySelector('#thread-ribbon-slot .studio-thread-ribbon'), document.querySelector('#thread-ribbon-slot .studio-tab-chip.active'), animate);
  morphPillGroup('settings-nav', document.getElementById('settings-nav-slot'), document.querySelector('#settings-nav-slot button[aria-current="page"]'), animate);
}

function wireDrawerBoundsSync() {
  for (const id of ['left-sidebar-el', 'right-explorer-el']) {
    const el = document.getElementById(id);
    if (!el || el._boundsSyncWired) continue;
    el._boundsSyncWired = true;
    el.addEventListener('transitionend', (ev) => {
      if (ev.target === el && (ev.propertyName === 'width' || ev.propertyName === 'flex-basis')) {
        if (currentState) syncNativeBrowserBounds(currentState);
      }
    });
  }
}

function render(s) {
  currentState = s;
  if (typeof s.showSplashScreen === 'boolean') {
    try {
      window.localStorage?.setItem('wiggle.showSplashScreen', s.showSplashScreen ? '1' : '0');
    } catch {}
  }
  if (typeof window.__wiggleSyncSplashBoot === 'function') {
    window.__wiggleSyncSplashBoot(s);
  }

  const isLightNow = Boolean(s.isLight);
  const themeSwitched = prevThemeLight !== null && prevThemeLight !== isLightNow;
  prevThemeLight = isLightNow;

  const doRender = () => {
    applyRootAttributes(s);

    const root = document.getElementById('root');
    if (!root) return;

    const nextPops = collectOpenPops(s);
    captureClosingPopGhosts(nextPops);

    const firstShellMount = !document.getElementById('topbar-slot');
  if (firstShellMount) {
    root.innerHTML = `<div class="studio-shell matte-controls" data-window-controls="" data-explorer="${s.auxOpen ? 'open' : 'collapsed'}" data-sidebar-collapsed="${s.sidebarOpen ? 'false' : 'true'}">
        <div id="topbar-slot"></div>
        <div class="studio-body">
          <aside id="left-sidebar-el" class="studio-drawer" data-collapsed="true">
            <div id="left-sidebar-content" class="studio-drawer-inner"></div>
          </aside>
          <main class="studio-stage">
            <div id="workspace-frame-content" style="flex:1;min-width:0;min-height:0;display:flex;flex-direction:column"></div>
          </main>
        </div>
        <div id="modals-slot"></div>
      </div>`;
    wireDrawerBoundsSync();
  } else {
    const shell = root.querySelector('.studio-shell');
    if (shell) {
      shell.setAttribute('data-explorer', s.auxOpen ? 'open' : 'collapsed');
      shell.setAttribute('data-sidebar-collapsed', s.sidebarOpen ? 'false' : 'true');
    }
  }

  const msgEl = document.getElementById('transcript-messages');
  const prevScrollTop = msgEl ? msgEl.scrollTop : 0;

  patchTopBar(s);

  const leftSb = document.getElementById('left-sidebar-el');
  const showLeft = Boolean(s.sidebarOpen);
  if (leftSb) {
    const wasCollapsed = leftSb.getAttribute('data-collapsed') === 'true';
    leftSb.setAttribute('data-collapsed', showLeft ? 'false' : 'true');
    if (showLeft) {
      patchSidebar(s);
      if (wasCollapsed && !firstShellMount) {
        const inner = document.getElementById('left-sidebar-content');
        if (inner) staggerReveal(inner, '.studio-session-row, .sidebar-row, .session-item', 16, 8);
      }
    }
  }

  const frameContent = document.getElementById('workspace-frame-content');
  const isHome = !s.items || s.items.length === 0;
  const activeSessId = s.activeId ?? -1;
  const sec = s.settingsSection ?? 0;

  if (frameContent) {
    if (!document.getElementById('chat-pane-slot')) {
      frameContent.innerHTML = `<div class="studio-panes">
        <section id="chat-pane-slot" class="chat-pane"></section>
        <aside id="right-explorer-el" class="explorer">
          <div id="explorer-head-slot" class="explorer-head"></div>
          <div id="explorer-body" class="explorer-content"></div>
        </aside>
        <div class="pane-resize-handle"></div>
      </div>`;
      wireDrawerBoundsSync();
    }
    const rightExp = document.getElementById('right-explorer-el');
    const expBody = document.getElementById('explorer-body');
    if (rightExp && expBody) {
      rightExp.classList.toggle('collapsed', !s.auxOpen);
      expBody.style.pointerEvents = s.auxOpen ? 'auto' : 'none';
    }
    patchExplorerHead(s);
    if (!s.settingsOpen) {
      const switchedFromSettings = lastSettingsOpen === true;
      const fromHomeSend = pendingHomeComposerTop !== null && !isHome;
      const chatChanged = lastSessionId !== -1 && (lastSessionId !== activeSessId || lastIsHome !== isHome);
      if (lastSessionId !== -1 && lastSessionId !== activeSessId) {
        localBrowser.inlineArtifacts = [];
        localBrowser.selectedInlineId = '';
        localBrowser.artifactViewMode = 'preview';
      }
      if (chatChanged && !switchedFromSettings && !fromHomeSend) {
        const chatSlot = document.getElementById('chat-pane-slot');
        const outgoingView = chatSlot?.querySelector('.studio-home, .threadview');
        if (outgoingView) spawnExitGhost(outgoingView, 'screen-fade');
      }
      patchChatPane(s, { animateNewMsgs: !chatChanged && !switchedFromSettings });
      if ((chatChanged || switchedFromSettings || firstShellMount) && !window.__wiggleSplashActive) {
        const chatSlot = document.getElementById('chat-pane-slot');
        const incomingView = chatSlot?.querySelector('.studio-home, .threadview');
        if (chatChanged && !switchedFromSettings && !fromHomeSend && incomingView) {
          playEnterMorph(incomingView, 'screen');
        }
        if (isHome && (chatChanged || switchedFromSettings || firstShellMount)) {
          choreographHomeHub();
        }
      }

      if (s.browserUrl && s.browserUrl !== localBrowser.lastRustUrl) {
        localBrowser.lastRustUrl = s.browserUrl;
        localBrowser.url = s.browserUrl;
        localBrowser.input = s.browserUrl;
        localDrafts['local-browser-url'] = s.browserUrl;
      }
      const freshToggle = (Date.now() - recentToggleAt) < 420 ? recentToggleKey : '';
      const tabChanged = s.auxOpen && lastRightTab !== -1 && lastRightTab !== s.rightTab;
      const tabDir = s.rightTab >= lastRightTab ? 'panel-fwd' : 'panel-back';
      if (tabChanged && !switchedFromSettings && expBody) {
        spawnExitGhost(expBody, tabDir);
      }
      if (s.auxOpen && s.rightTab === 0 && document.getElementById('local-browser-shell')) {
        syncLocalBrowserDom(s);
      } else {
        patchRegion('explorer-body', renderExplorerBody(s, freshToggle, localBrowser));
        syncNativeBrowserBounds(s);
      }
      if (tabChanged && !switchedFromSettings && expBody) {
        playEnterMorph(expBody, tabDir);
        if (s.rightTab === 6) {
          staggerReveal(expBody, '.new-tab-item', 22, 6);
        }
      }
      if (pendingHomeComposerTop !== null && !isHome) {
        const dockedBox = document.querySelector('.threadview .studio-composer-dock');
        const streamLane = document.querySelector('.threadview .thread-transcript');
        if (streamLane) {
          streamLane.animate(
            [
              { opacity: 0, transform: 'translate3d(0, 22px, 0)', filter: 'blur(5px)' },
              { opacity: 1, transform: 'translate3d(0, 0, 0)', filter: 'blur(0px)' },
            ],
            { duration: 600, delay: 110, easing: 'cubic-bezier(0.16, 1, 0.3, 1)', fill: 'backwards' }
          );
        }
        if (dockedBox) {
          const toRect = dockedBox.getBoundingClientRect();
          const deltaY = pendingHomeComposerTop - toRect.top;
          if (Math.abs(deltaY) > 12) {
            dockedBox.animate(
              [
                { transform: `translate3d(0, ${deltaY}px, 0) scale(1.014)` },
                { transform: 'translate3d(0, 5px, 0) scale(0.998)', offset: 0.76 },
                { transform: 'translate3d(0, 0, 0) scale(1)' },
              ],
              { duration: 760, easing: 'cubic-bezier(0.16, 1, 0.3, 1)' }
            );
          }
        }
        pendingHomeComposerTop = null;
      }
      lastRightTab = s.rightTab;
      lastSessionId = activeSessId;
      lastIsHome = isHome;
    }
    const studioShell = document.querySelector('.studio-shell');
    if (studioShell) studioShell.classList.toggle('is-settings-blurred', Boolean(s.settingsOpen));
    let settingsModalRoot = document.getElementById('settings-modal-root');
    if (s.settingsOpen) {
      const opening = lastSettingsOpen === false || !settingsModalRoot;
      if (!settingsModalRoot) {
        settingsModalRoot = document.createElement('div');
        settingsModalRoot.id = 'settings-modal-root';
        settingsModalRoot.className = 'settings-modal-backdrop';
        settingsModalRoot.innerHTML = `<div class="settings-modal-dialog" role="dialog" aria-modal="true" aria-label="Settings">
          <div class="settings-modal-inner">${renderSettingsOverlay(s, settingsSearchQuery)}</div>
        </div>`;
        settingsModalRoot.addEventListener('click', (ev) => {
          if (ev.target === settingsModalRoot) setProp('settingsOpen', false);
        });
        document.body.appendChild(settingsModalRoot);
        const dialog = settingsModalRoot.querySelector('.settings-modal-dialog');
        if (opening && dialog) {
          playEnterMorph(dialog, 'popover');
          staggerReveal(dialog, '.settings-card', 20, 6);
        }
      } else {
        patchRegion('settings-nav-slot', renderSettingsNav(s, settingsSearchQuery));
        const contentSlot = document.getElementById('settings-content-slot');
        const secChanged = lastSettingsSec !== -1 && lastSettingsSec !== sec;
        const secDir = sec >= lastSettingsSec ? 'panel-fwd' : 'panel-back';
        if (secChanged && contentSlot) spawnExitGhost(contentSlot, secDir);
        patchRegion('settings-content-slot', renderSettingsContentInner(s));
        if (secChanged && contentSlot) {
          playEnterMorph(contentSlot, secDir);
          staggerReveal(contentSlot, '.settings-card', 18, 6);
        }
      }
      lastSettingsSec = sec;
    } else if (settingsModalRoot) {
      const dialog = settingsModalRoot.querySelector('.settings-modal-dialog');
      if (dialog) spawnExitGhost(dialog, 'popover');
      settingsModalRoot.remove();
    }
    lastSettingsOpen = Boolean(s.settingsOpen);
  }

  const currModalKey = s.updateModalOpen ? 'update' : s.attachmentPreviewOpen ? 'attachmentpreview' : s.deleteConfirmOpen ? 'deleteconfirm' : s.newProjectOpen ? 'newproject' : s.projectPickerOpen ? 'project' : s.helpModalOpen ? 'help' : localPop.cmdk ? 'cmdk' : '';
  const modalsSlot = document.getElementById('modals-slot');
  if (prevModalKey && prevModalKey !== currModalKey && modalsSlot) {
    const ghosted = spawnExitGhost(modalsSlot.querySelector('.modal-backdrop'), 'modal-backdrop');
    if (ghosted && !currModalKey && s.auxOpen && s.rightTab === 0 && localBrowser.url) {
      suppressNativeUntil = Date.now() + 185;
      setTimeout(() => {
        if (currentState) syncNativeBrowserBounds(currentState);
      }, 190);
    }
  }
  const rustModalHtml = renderModals(s);
  if (rustModalHtml) {
    if (currModalKey === 'update' && prevModalKey === 'update' && modalsSlot?.querySelector('.upd-modal-backdrop')) {
      const tpl = document.createElement('template');
      tpl.innerHTML = rustModalHtml;
      const pairs = [
        ['.upd-modal-head', '.upd-modal-head'],
        ['.upd-progress-block', '.upd-progress-block'],
        ['.upd-foot-actions', '.upd-foot-actions'],
      ];
      for (const [nextSel, curSel] of pairs) {
        const n = tpl.content.querySelector(nextSel);
        const c = modalsSlot.querySelector(curSel);
        if (n && c && c.innerHTML !== n.innerHTML) c.innerHTML = n.innerHTML;
      }
      const nextPanel = tpl.content.querySelector('.upd-modal-panel');
      const curPanel = modalsSlot.querySelector('.upd-modal-panel');
      if (nextPanel && curPanel) {
        const nextLabel = nextPanel.getAttribute('aria-label') || '';
        if (nextLabel && curPanel.getAttribute('aria-label') !== nextLabel) {
          curPanel.setAttribute('aria-label', nextLabel);
        }
      }
      const nextNotes = tpl.content.querySelector('.upd-notes-wrap');
      const curNotes = modalsSlot.querySelector('.upd-notes-wrap');
      const curBody = modalsSlot.querySelector('.upd-modal-body');
      if (nextNotes && curNotes) {
        if (curNotes.innerHTML !== nextNotes.innerHTML) curNotes.innerHTML = nextNotes.innerHTML;
      } else if (nextNotes && !curNotes && curBody) {
        curBody.appendChild(nextNotes);
      } else if (!nextNotes && curNotes) {
        curNotes.remove();
      }
    } else if (currModalKey === 'newproject' && prevModalKey === 'newproject' && modalsSlot?.querySelector('.np-modal-backdrop')) {
      const tpl = document.createElement('template');
      tpl.innerHTML = rustModalHtml;
      const nextBody = tpl.content.querySelector('.np-modal-body');
      const curBody = modalsSlot.querySelector('.np-modal-body');
      const nextFoot = tpl.content.querySelector('.np-modal-foot');
      const curFoot = modalsSlot.querySelector('.np-modal-foot');
      if (nextBody && curBody && curBody.innerHTML !== nextBody.innerHTML) {
        const hadFocus = document.activeElement?.id === 'new-project-name';
        const selStart = hadFocus ? document.activeElement.selectionStart : null;
        const selEnd = hadFocus ? document.activeElement.selectionEnd : null;
        curBody.innerHTML = nextBody.innerHTML;
        if (hadFocus) {
          const inp = document.getElementById('new-project-name');
          if (inp) {
            inp.focus();
            if (selStart !== null && selEnd !== null) {
              try { inp.setSelectionRange(selStart, selEnd); } catch {}
            }
          }
        }
      }
      if (nextFoot && curFoot && curFoot.innerHTML !== nextFoot.innerHTML) {
        curFoot.innerHTML = nextFoot.innerHTML;
      }
    } else {
      patchRegion('modals-slot', rustModalHtml);
    }
  } else if (localPop.cmdk) {
    if (document.getElementById('wiggle-cmdk') && document.getElementById('cmdk-list')) {
      patchRegion('cmdk-list', renderCmdkListHtml(s));
    } else {
      patchRegion('modals-slot', renderCmdkModal(s));
      setTimeout(() => document.getElementById('cmdk-search-input')?.focus(), 0);
    }
  } else {
    patchRegion('modals-slot', '');
  }
  if (currModalKey && currModalKey !== prevModalKey && modalsSlot) {
    if (currModalKey === 'newproject') {
      // CSS @keyframes npScrimIn / npPanelIn with fill-mode:both handle frame-0 entrance with zero blink.
      setTimeout(() => document.getElementById('new-project-name')?.focus(), 0);
    } else if (currModalKey === 'update') {
      // CSS @keyframes npScrimIn / npPanelIn handle smooth zero-flicker entrance.
    } else {
      playBackdropEnter(modalsSlot.querySelector('.modal-backdrop'));
    }
  }
  prevModalKey = currModalKey;

  animateOpenedPops(nextPops);
  syncMorphIndicators();
  syncNativeBrowserBounds(s);

  for (const [id, val] of Object.entries(localDrafts)) {
    const inp = document.getElementById(id);
    if (inp && inp !== document.activeElement && inp.value !== val) {
      inp.value = val;
    }
  }
  if (s.renamingId >= 0 && s.renamingId !== lastRenameId) {
    lastRenameId = s.renamingId;
    const ren = document.getElementById('sidebar-rename-input');
    if (ren) {
      ren.focus();
      ren.select();
    }
  } else if (s.renamingId < 0) {
    lastRenameId = -1;
  }

  const ptyScroll = document.getElementById('pty-scroll-box');
  if (ptyScroll && s.ptyRunning) {
    const ptyPinned = (ptyScroll.scrollTop + ptyScroll.clientHeight) >= (ptyScroll.scrollHeight - 40);
    if (ptyPinned) {
      ptyScroll.scrollTop = ptyScroll.scrollHeight;
    }
  }

  const newMsgEl = document.getElementById('transcript-messages');
  const itemCount = Array.isArray(s.items) ? s.items.length : 0;
  const sessId = s.activeId ?? -1;
  const switchedChat = sessId !== lastTranscriptSessionId;
  const newMessageArrived = !switchedChat && itemCount > lastTranscriptItemCount;
  lastTranscriptSessionId = sessId;
  lastTranscriptItemCount = itemCount;

  if (newMsgEl) {
    if (switchedChat) {
      scrollTranscriptToBottom(false);
    } else if (newMessageArrived && transcriptPinnedBottom) {
      scrollTranscriptToBottom(true);
    } else if (transcriptPinnedBottom && Date.now() >= programmaticScrollUntil) {
      scrollTranscriptToBottom(false);
    } else if (!transcriptPinnedBottom) {
      newMsgEl.scrollTop = prevScrollTop;
    }
  } else {
    transcriptPinnedBottom = true;
  }
  };

  if (themeSwitched && typeof document.startViewTransition === 'function' && !prefersReducedMotion()) {
    try {
      const origin = window.__themeOrigin || { x: Math.round(window.innerWidth / 2), y: Math.round(window.innerHeight / 2) };
      const transition = document.startViewTransition(() => { doRender(); });
      transition.ready.then(() => {
        const w = window.innerWidth, h = window.innerHeight;
        const ox = origin.x, oy = origin.y;
        const maxR = Math.ceil(Math.hypot(Math.max(ox, w - ox), Math.max(oy, h - oy))) + 10;
        // Functional reveal: circle grows from origin (reliable).
        document.documentElement.animate(
          [
            { clipPath: `circle(0px at ${ox}px ${oy}px)` },
            { clipPath: `circle(${maxR}px at ${ox}px ${oy}px)` }
          ],
          { duration: 1100, easing: 'cubic-bezier(0.1, 0.7, 0.2, 1)', pseudoElement: '::view-transition-new(root)' }
        );

        // 3D venom torus ring expanding from origin, rendered with WebGL2 (real 3D lighting).
        try {
          const dialog = document.createElement('div');
          dialog.setAttribute('popover', 'manual');
          dialog.style.cssText = 'position:fixed;inset:0;margin:0;border:0;padding:0;background:transparent;pointer-events:none;';
          const cvs = document.createElement('canvas');
          cvs.style.cssText = 'width:100%;height:100%;display:block;';
          dialog.appendChild(cvs);
          document.body.appendChild(dialog);
          try { dialog.showPopover(); } catch (e) {}
          const dpr = window.devicePixelRatio || 1;
          const cw = w, ch = h;
          cvs.width = Math.round(cw * dpr);
          cvs.height = Math.round(ch * dpr);
          const gl = cvs.getContext('webgl2', { alpha: true, antialias: true });
          if (!gl) throw new Error('no webgl2');
          gl.viewport(0, 0, cvs.width, cvs.height);
          gl.enable(gl.DEPTH_TEST);
          gl.enable(gl.BLEND);
          gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

          const VERT = `#version 300 es
          in float aU;
          in float aV;
          uniform float uMajor;
          uniform float uMinor;
          uniform float uTime;
          uniform mat4 uMVP;
          out vec3 vNorm;
          out vec3 vPos;
          void main(){
            float cu=cos(aU), su=sin(aU);
            float cv=cos(aV), sv=sin(aV);
            float mr = uMinor;
            vec3 p = vec3((uMajor + mr*cv)*cu, (uMajor + mr*cv)*su, mr*sv);
            vec3 n = vec3(cv*cu, cv*su, sv);
            vPos = p;
            vNorm = n;
            gl_Position = uMVP * vec4(p, 1.0);
          }`;
          const FRAG = `#version 300 es
          precision highp float;
          in vec3 vNorm;
          in vec3 vPos;
          uniform float uOpacity;
          out vec4 outColor;
          void main(){
            vec3 n = normalize(vNorm);
            vec3 L = normalize(vec3(0.4, 0.6, 0.8));
            float diff = max(dot(n, L), 0.0);
            vec3 col = vec3(0.05, 0.05, 0.06);
            col += vec3(0.12) * diff;
            outColor = vec4(col, uOpacity);
          }`;
          function compile(type, src){ const s=gl.createShader(type); gl.shaderSource(s,src); gl.compileShader(s); if(!gl.getShaderParameter(s,gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s)); return s; }
          const prog = gl.createProgram();
          gl.attachShader(prog, compile(gl.VERTEX_SHADER, VERT));
          gl.attachShader(prog, compile(gl.FRAGMENT_SHADER, FRAG));
          gl.linkProgram(prog);
          if(!gl.getProgramParameter(prog,gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(prog));
          gl.useProgram(prog);

          // torus geometry
          const majorSegs = 96, minorSegs = 24;
          const uArr = [], vArr = [], idx = [];
          for (let i = 0; i <= majorSegs; i++) {
            for (let j = 0; j <= minorSegs; j++) {
              uArr.push((i / majorSegs) * Math.PI * 2);
              vArr.push((j / minorSegs) * Math.PI * 2);
            }
          }
          for (let i = 0; i < majorSegs; i++) {
            for (let j = 0; j < minorSegs; j++) {
              const a = i * (minorSegs + 1) + j;
              const b = a + (minorSegs + 1);
              const c = a + 1;
              const d = b + 1;
              idx.push(a, b, c, c, b, d);
            }
          }
          const uBuf = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, uBuf); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(uArr), gl.STATIC_DRAW);
          const locU = gl.getAttribLocation(prog, 'aU'); gl.enableVertexAttribArray(locU); gl.vertexAttribPointer(locU, 1, gl.FLOAT, false, 0, 0);
          const vBuf = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, vBuf); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(vArr), gl.STATIC_DRAW);
          const locV = gl.getAttribLocation(prog, 'aV'); gl.enableVertexAttribArray(locV); gl.vertexAttribPointer(locV, 1, gl.FLOAT, false, 0, 0);
          const iBuf = gl.createBuffer(); gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, iBuf); gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(idx), gl.STATIC_DRAW);

          const locMajor = gl.getUniformLocation(prog, 'uMajor');
          const locMinor = gl.getUniformLocation(prog, 'uMinor');
          const locTime = gl.getUniformLocation(prog, 'uTime');
          const locMVP = gl.getUniformLocation(prog, 'uMVP');
          const locOpacity = gl.getUniformLocation(prog, 'uOpacity');

          // orthographic MVP: world units = css pixels, origin at (ox,oy) -> center
          function buildMVP() {
            const cx = cw / 2, cy = ch / 2;
            // map origin (ox,oy) to (0,0) in clip space
            const sx = 2 / cw, sy = 2 / ch;
            // translate so origin is center: point (px,py) -> ((px-ox)*sx, -(py-oy)*sy)
            const m = new Float32Array(16);
            // column-major
            m[0] = sx; m[1] = 0; m[2] = 0; m[3] = 0;
            m[4] = 0; m[5] = -sy; m[6] = 0; m[7] = 0;
            m[8] = 0; m[9] = 0; m[10] = 1; m[11] = 0;
            m[12] = ox * sx - 1; m[13] = 1 - oy * sy; m[14] = 0; m[15] = 1;
            return m;
          }
          const mvp = buildMVP();
          gl.uniformMatrix4fv(locMVP, false, mvp);
          const minorRadius = Math.max(22, Math.min(40, Math.min(cw, ch) * 0.035));
          gl.uniform1f(locMinor, minorRadius);

          const dur = 1100;
          const animStart = performance.now();
          let raf;
          function ease(t) { return 1 - Math.pow(1 - t, 3); }
          function frame(now) {
            const t = Math.min(1, (now - animStart) / dur);
            const e = ease(t);
            const R = maxR * e;
            gl.clearColor(0, 0, 0, 0);
            gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
            gl.uniform1f(locMajor, Math.max(0.001, R));
            gl.uniform1f(locMinor, minorRadius);
            gl.uniform1f(locTime, (now - animStart) / 1000);
            gl.uniform1f(locOpacity, 1.0 - Math.max(0, (t - 0.75) / 0.25));
            gl.drawElements(gl.TRIANGLES, idx.length, gl.UNSIGNED_INT, 0);
            if (t < 1) {
              raf = requestAnimationFrame(frame);
            } else {
              let fStart = performance.now();
              function fade(now) {
                const ft = Math.min(1, (now - fStart) / 300);
                cvs.style.opacity = String(1 - ft);
                if (ft < 1) requestAnimationFrame(fade);
                else { try { dialog.hidePopover(); } catch (e) {} dialog.remove(); }
              }
              requestAnimationFrame(fade);
            }
          }
          raf = requestAnimationFrame(frame);
        } catch (err) {
          console.error('venom 3d torus failed', err);
        }
      }).catch(() => {});
      return;
    } catch (err) {
      console.error('theme spread transition failed', err);
    }
  }

  doRender();
}

window.__wiggleRender = function (snapshot) {
  render(snapshot);
};

// --- Global Event Delegation (Single-Click Responsive & Input Safe) ---

document.addEventListener('mousedown', (e) => {
  const resizeHandle = e.target.closest('.pane-resize-handle');
  if (resizeHandle) {
    e.preventDefault();
    const currentW = parseInt(getComputedStyle(document.documentElement).getPropertyValue('--explorer-width'), 10) || 440;
    explorerResize = { startX: e.clientX, startW: currentW };
    const shell = document.querySelector('.studio-shell');
    if (shell) shell.setAttribute('data-resizing', 'true');
    return;
  }
  const winBtn = e.target.closest('[data-action="win-min"], [data-action="win-max"], [data-action="win-close"]');
  if (winBtn) {
    const action = winBtn.getAttribute('data-action');
    lastWindowControlAt = Date.now();
    if (action === 'win-min') callRust('minimize');
    else if (action === 'win-max') callRust('toggle_maximize');
    else if (action === 'win-close') callRust('close_app');
    e.preventDefault();
    e.stopPropagation();
    return;
  }
  const drag = e.target.closest('[data-drag-strip]');
  if (drag && !e.target.closest('button, input, select, textarea, a, .picker-trigger, .segmented-control')) {
    if (e.detail === 2) {
      callRust('toggle_maximize');
    } else if (e.button === 0) {
      callRust('start_drag');
    }
  }
});

document.addEventListener('mousemove', (e) => {
  if (!explorerResize) return;
  const delta = explorerResize.startX - e.clientX;
  const maxW = Math.max(680, Math.floor(window.innerWidth * 0.65));
  const next = Math.min(maxW, Math.max(280, explorerResize.startW + delta));
  document.documentElement.style.setProperty('--explorer-width', `${next}px`);
  if (currentState) syncNativeBrowserBounds(currentState);
  syncPaneResizeHandle();
  syncMorphIndicators(false);
});

document.addEventListener('mouseup', () => {
  if (explorerResize) {
    explorerResize = null;
    const shell = document.querySelector('.studio-shell');
    if (shell) shell.removeAttribute('data-resizing');
    requestAnimationFrame(() => {
      if (currentState) syncNativeBrowserBounds(currentState);
      syncMorphIndicators(false);
    });
  }
});

let resizeMorphRaf = 0;
window.addEventListener('resize', () => {
  if (currentState) syncNativeBrowserBounds(currentState);
  if (!resizeMorphRaf) {
    resizeMorphRaf = requestAnimationFrame(() => {
      resizeMorphRaf = 0;
      syncMorphIndicators(false);
    });
  }
});

document.addEventListener('pointerdown', (e) => {
  const trigger = e.target.closest('button, [data-action]');
  if (trigger) recordTriggerOrigin(trigger);
}, true);

document.addEventListener('click', (e) => {
  const sum = e.target?.closest?.('summary.act-subgroup-sum');
  if (sum && !e.defaultPrevented && !e.target.closest('[data-action]')) {
    const det = sum.closest('details.act-subgroup');
    if (det) {
      const acts = det.closest('.acts');
      const turnKey = getTurnKey(acts, 0);
      const list = det.parentElement;
      const idx = list ? Array.from(list.children).indexOf(det) : 0;
      const key = getSubgroupKey(det, turnKey, idx);
      rememberSubgroupOverride(key, !det.open);
    }
  }

  const ext = e.target.closest('[data-ext-url]');
  if (ext) {
    e.preventDefault();
    const u = (ext.getAttribute('data-ext-url') || '').trim();
    if (isSafeExternalUrl(u)) callRust('open_external', [u]);
    return;
  }

  const insidePopover = Boolean(e.target.closest('.header-menu, .agent-menu, .effort-menu, .chat-effort-popover, .context-popover, .workspace-panel'));
  const btn = e.target.closest('[data-action]');
  if (btn) {
    try {
      const _r = btn.getBoundingClientRect();
      window.__themeOrigin = { x: Math.round(_r.left + _r.width / 2), y: Math.round(_r.top + _r.height / 2) };
    } catch {}
  }
  if (!btn) {
    if (!insidePopover) {
      const anyOpen = Object.values(localPop).some(Boolean);
      if (anyOpen) {
        closeMenus();
        if (currentState) render(currentState);
      }
      if (currentState?.modelPickerOpen) {
        setProp('modelPickerOpen', false);
      }
    }
    return;
  }

  const action = btn.getAttribute('data-action');
  if (action !== 'toggle-model-picker' && !btn.closest('.agent-menu') && currentState?.modelPickerOpen) {
    setProp('modelPickerOpen', false);
  }

  switch (action) {
    case 'win-min': if (Date.now() - lastWindowControlAt < 500) break; callRust('minimize'); break;
    case 'win-max': if (Date.now() - lastWindowControlAt < 500) break; callRust('toggle_maximize'); break;
    case 'win-close': if (Date.now() - lastWindowControlAt < 500) break; callRust('close_app'); break;
    case 'toggle-sidebar':
      if (currentState.settingsOpen) {
        setProp('settingsOpen', false);
        setProp('sidebarOpen', true);
      } else {
        setProp('sidebarOpen', !currentState.sidebarOpen);
      }
      break;
    case 'set-code-chat': callRust('toggle_code_chat_mode', [Number(btn.getAttribute('data-val'))]); break;
    case 'toggle-aux': callRust('toggle_aux_panel'); break;
    case 'switch-right-tab': {
      const nextId = Number(btn.getAttribute('data-id'));
      const isDockToggle = btn.hasAttribute('data-dock-toggle');
      closeMenus();
      if (currentState?.modelPickerOpen) setProp('modelPickerOpen', false);
      setProp('settingsOpen', false);
      if (isDockToggle && currentState?.auxOpen && currentState.rightTab === nextId) {
        callRust('toggle_aux_panel');
      } else {
        callRust('switch_right_tab', [nextId]);
      }
      break;
    }
    case 'toggle-theme':
      closeMenus();
      callRust('select_palette', [currentState?.isLight ? 'wiggle' : 'wiggle-light']);
      break;
    case 'close-right-tab':
      closeMenus();
      callRust('close_right_tab', [Number(btn.getAttribute('data-id'))]);
      break;
    case 'go-home':
      closeMenus();
      setProp('settingsOpen', false);
      callRust('go_home');
      break;
    case 'open-settings':
      closeMenus();
      setProp('settingsOpen', true);
      break;
    case 'open-settings-general':
      closeMenus();
      setProp('settingsSection', 0);
      setProp('settingsOpen', true);
      break;
    case 'open-settings-sec':
      closeMenus();
      setProp('settingsSection', Number(btn.getAttribute('data-sec')) || 0);
      setProp('settingsOpen', true);
      break;
    case 'open-account':
      closeMenus();
      setProp('settingsSection', 2);
      setProp('settingsOpen', true);
      break;
    case 'close-settings':
      setProp('settingsOpen', false);
      break;
    case 'select-settings-section':
      setProp('settingsSection', Number(btn.getAttribute('data-sec')));
      break;
    case 'open-help':
      closeMenus();
      setProp('helpModalOpen', true);
      break;
    case 'close-modals':
      if (btn.classList.contains('modal-backdrop') && e.target.closest('.modal-panel')) break;
      localPop.cmdk = false;
      cmdkQuery = '';
      setProp('projectPickerOpen', false);
      setProp('helpModalOpen', false);
      if (currentState) render(currentState);
      break;
    case 'toggle-cmdk':
      localPop = { ...localPop, cmdk: !localPop.cmdk, threadMenu: false, manageMenu: false, localMenu: false, bellMenu: false, accountMenu: false, contextMenu: false };
      cmdkQuery = '';
      cmdkIdx = 0;
      if (currentState) render(currentState);
      break;
    case 'run-cmdk': {
      const items = buildCmdkItems(currentState, cmdkQuery);
      const item = items[Number(btn.getAttribute('data-idx'))];
      closeMenus();
      cmdkQuery = '';
      if (item && item.run) item.run();
      if (currentState) render(currentState);
      break;
    }
    case 'toggle-thread-menu':
      localPop = { ...localPop, threadMenu: !localPop.threadMenu, manageMenu: false, localMenu: false, bellMenu: false, accountMenu: false, contextMenu: false };
      render(currentState);
      break;
    case 'toggle-manage-menu':
      localPop = { ...localPop, manageMenu: !localPop.manageMenu, threadMenu: false, localMenu: false, bellMenu: false, accountMenu: false, contextMenu: false };
      render(currentState);
      break;
    case 'toggle-local-menu':
      localPop = { ...localPop, localMenu: !localPop.localMenu, threadMenu: false, manageMenu: false, effortMenu: false, contextMenu: false };
      render(currentState);
      break;
    case 'toggle-effort-menu':
      localPop = { ...localPop, effortMenu: !localPop.effortMenu, localMenu: false, contextMenu: false };
      render(currentState);
      break;
    case 'toggle-bell':
      localPop = { ...localPop, bellMenu: !localPop.bellMenu, threadMenu: false, manageMenu: false, accountMenu: false };
      if (localPop.bellMenu) callRust('mark_notifications_read');
      render(currentState);
      break;
    case 'toggle-account-menu':
      localPop = { ...localPop, accountMenu: !localPop.accountMenu, bellMenu: false, threadMenu: false, manageMenu: false };
      render(currentState);
      break;
    case 'toggle-home-branch':
      localPop = { ...localPop, homeBranchMenu: !localPop.homeBranchMenu };
      render(currentState);
      break;
    case 'toggle-context-menu':
      localPop = { ...localPop, contextMenu: !localPop.contextMenu, localMenu: false, effortMenu: false };
      render(currentState);
      break;
    case 'toggle-model-picker':
      if ((currentState?.codeChatMode ?? 0) === 1) break;
      closeMenus();
      setProp('modelPickerOpen', !currentState.modelPickerOpen);
      break;
    case 'select-tab': closeMenus(); callRust('select_tab', [Number(btn.getAttribute('data-id'))]); break;
    case 'close-tab': closeMenus(); callRust('close_tab', [Number(btn.getAttribute('data-id'))]); break;
    case 'new-tab': closeMenus(); callRust('new_tab'); break;
    case 'new-session': setProp('settingsOpen', false); callRust('new_session'); break;
    case 'new-chat-project': setProp('settingsOpen', false); callRust('new_chat_in_project', [btn.getAttribute('data-path') || '']); break;
    case 'toggle-project-expand': callRust('toggle_project_expand', [btn.getAttribute('data-path') || '']); break;
    case 'select-project': setProp('projectPickerOpen', false); callRust('select_project', [btn.getAttribute('data-path') || '']); break;
    case 'pick-project': setProp('projectPickerOpen', false); callRust('pick_project'); break;
    case 'close-new-project':
      if (btn.classList.contains('modal-backdrop') && e.target.closest('.modal-panel')) break;
      setProp('newProjectOpen', false); callRust('cancel_new_project'); break;
    case 'dismiss-update-modal':
      if (btn.classList.contains('modal-backdrop') && e.target.closest('.modal-panel')) break;
      if (currentState?.updateStatus === 'installing') break;
      callRust('dismiss_update_modal'); break;
    case 'check-for-updates': callRust('check_for_updates'); break;
    case 'start-update-download': callRust('start_update_download'); break;
    case 'cancel-update-download': callRust('cancel_update_download'); break;
    case 'install-update-now': callRust('install_update_now'); break;
    case 'open-update-modal': callRust('open_update_modal'); break;
    case 'close-delete-confirm':
      if (btn.classList.contains('modal-backdrop') && e.target.closest('.modal-panel')) break;
      setProp('deleteConfirmOpen', false); break;
    case 'confirm-delete': {
      const kind = btn.getAttribute('data-kind') || pendingDeleteConfirm.kind || currentState?.deleteConfirmKind || '';
      const target = btn.getAttribute('data-target') || pendingDeleteConfirm.target || currentState?.deleteConfirmTarget || '';
      pendingDeleteConfirm = { kind: '', target: '' };
      if (kind === 'project') {
        if (target) callRust('delete_project', [target]);
      } else {
        callRust('delete_session', [Number(target)]);
      }
      setProp('deleteConfirmOpen', false);
      break;
    }
    case 'open-new-project':
      setProp('projectPickerOpen', false);
      setProp('newProjectOpen', true);
      setProp('newProjectTab', 0);
      setProp('newProjectTemplate', 'web');
      break;
    case 'pick-new-project-folder': callRust('pick_new_project_folder'); break;
    case 'clear-new-project-folder':
      setProp('newProjectFolder', '');
      break;
    case 'new-project-tab':
      setProp('newProjectTab', Number(btn.getAttribute('data-tab')));
      setTimeout(() => document.getElementById('new-project-name')?.focus(), 0);
      break;
    case 'select-new-project-template':
      setProp('newProjectTemplate', btn.getAttribute('data-val') || 'web');
      break;
    case 'create-new-project': {
      const name = (document.getElementById('new-project-name')?.value || currentState?.newProjectName || '').trim();
      const folder = (currentState?.newProjectFolder || '').trim();
      if (!name && !folder) {
        document.getElementById('new-project-name')?.focus();
        break;
      }
      callRust('create_new_project', [name, folder]);
      break;
    }
    case 'select-session': setProp('settingsOpen', false); callRust('select_session', [Number(btn.getAttribute('data-id'))]); break;
    case 'begin-rename': callRust('begin_rename', [Number(btn.getAttribute('data-id'))]); break;
    case 'archive-session': case 'restore-session': callRust('toggle_archive_session', [Number(btn.getAttribute('data-id'))]); break;
    case 'delete-session': openDeleteConfirm('session', btn.getAttribute('data-id')); break;
    case 'focus-search':
    case 'toggle-sidebar-search':
      sidebarSearchOpen = !sidebarSearchOpen || action === 'focus-search';
      if (currentState) render(currentState);
      if (sidebarSearchOpen) {
        setTimeout(() => document.getElementById('sidebar-query-input')?.focus(), 0);
      } else if (currentState?.query) {
        callRust('query_changed', ['']);
      }
      break;
    case 'fork-session': closeMenus(); callRust('fork_session'); break;
    case 'compact-context': closeMenus(); callRust('compact_context'); break;
    case 'clear-chat': closeMenus(); callRust('send_composer', ['/clear']); break;
    case 'run-review': closeMenus(); callRust('run_review'); break;
    case 'restart-engine': closeMenus(); callRust('restart_engine'); break;
    case 'open-external-terminal': closeMenus(); callRust('open_external_terminal'); break;
    case 'create-worktree': closeMenus(); callRust('create_worktree', ['']); break;
    case 'create-worktree-named': {
      const val = document.getElementById('local-new-worktree-input')?.value || '';
      localDrafts['local-new-worktree-input'] = '';
      closeMenus();
      callRust('create_worktree', [val]);
      break;
    }
    case 'switch-worktree': closeMenus(); callRust('switch_worktree', [btn.getAttribute('data-path') || '']); break;
    case 'remove-worktree': callRust('remove_worktree', [btn.getAttribute('data-path') || '']); break;
    case 'checkout-branch-btn': closeMenus(); callRust('checkout_branch', [btn.getAttribute('data-branch') || '']); break;
    case 'checkout-new-branch-local': {
      const b = document.getElementById('local-new-branch-input')?.value || '';
      localDrafts['local-new-branch-input'] = '';
      closeMenus();
      callRust('checkout_new_branch', [b]);
      break;
    }
    case 'send-plan-to-code': {
      const planText = (btn.getAttribute('data-text') || '').trim();
      closeMenus();
      callRust('send_plan_to_code', [planText]);
      break;
    }
    case 'regenerate-reply': {
      closeMenus();
      callRust('regenerate_last_reply');
      break;
    }
    case 'export-chat': {
      closeMenus();
      callRust('export_chat_markdown');
      break;
    }
    case 'copy-conversation': {
      closeMenus();
      let arts = [];
      try { arts = JSON.parse(currentState?.chatArtifactsJson || '[]'); } catch {}
      const md = buildConversationMarkdown(currentState?.items || [], currentState?.activeName || 'Chat', arts);
      callRust('copy_text', [md]);
      showComposerHint('Copied full conversation as Markdown.', 2600);
      if (currentState) render(currentState);
      break;
    }
    case 'open-artifact': {
      const id = btn.getAttribute('data-id') || '';
      localBrowser.selectedInlineId = '';
      localBrowser.artifactViewMode = 'preview';
      callRust('open_chat_artifact', [id]);
      break;
    }
    case 'open-inline-artifact': {
      const id = btn.getAttribute('data-id') || '';
      const kind = btn.getAttribute('data-kind') || 'markdown';
      const title = btn.getAttribute('data-title') || 'Snippet';
      const content = btn.getAttribute('data-content') || '';
      if (id && content) {
        const list = Array.isArray(localBrowser.inlineArtifacts)
          ? localBrowser.inlineArtifacts.filter((a) => a.id !== id)
          : [];
        list.push({ id, kind, title, content, isInline: true });
        localBrowser.inlineArtifacts = list.slice(-12);
        localBrowser.selectedInlineId = id;
        localBrowser.artifactViewMode = 'preview';
      }
      if (currentState?.auxOpen && currentState.rightTab === 7) {
        patchRegion('explorer-body', renderExplorerBody(currentState, recentToggleKey, localBrowser));
      } else {
        callRust('open_chat_artifact', ['']);
      }
      break;
    }
    case 'select-inline-artifact': {
      localBrowser.selectedInlineId = btn.getAttribute('data-id') || '';
      localBrowser.artifactViewMode = 'preview';
      if (currentState) {
        patchRegion('explorer-body', renderExplorerBody(currentState, recentToggleKey, localBrowser));
      }
      break;
    }
    case 'preview-attachment': {
      const path = btn.getAttribute('data-path') || '';
      if (path) callRust('preview_attachment_copy', [path]);
      break;
    }
    case 'close-attachment-preview': {
      if (btn.classList.contains('modal-backdrop') && e.target.closest('.modal-panel')) break;
      callRust('close_attachment_preview', []);
      setProp('attachmentPreviewOpen', false);
      break;
    }
    case 'download-artifact': {
      const id = btn.getAttribute('data-id') || '';
      callRust('download_chat_artifact', [id]);
      break;
    }
    case 'toggle-artifact-view': {
      localBrowser.artifactViewMode = btn.getAttribute('data-val') === 'code' ? 'code' : 'preview';
      if (currentState) {
        patchRegion('explorer-body', renderExplorerBody(currentState, recentToggleKey, localBrowser));
      }
      break;
    }
    case 'open-source-url': {
      const u = (btn.getAttribute('data-url') || '').trim();
      if (isSafeExternalUrl(u)) callRust('open_external', [u]);
      break;
    }
    case 'send-prompt': {
      const promptText = btn.getAttribute('data-prompt') || '';
      if (/\s$/.test(promptText)) {
        prefillComposerAndFocus(promptText);
        break;
      }
      showComposerHint('');
      if (!isInlineComposerCommand(promptText) && !willOpenNewProjectModal(promptText)) {
        playSendTransition(promptText);
        document.querySelectorAll('.composer-box').forEach((b) => b.classList.add('is-glow-off'));
      }
      callRust('send_prompt', [promptText]);
      break;
    }
    case 'send-composer': {
      const box = document.getElementById('composer-input');
      const val = box ? box.value : (currentState?.composer || '');
      submitComposerValue(val);
      break;
    }
    case 'steer-turn': {
      const box = document.getElementById('composer-input');
      const val = box ? box.value : (currentState?.composer || '');
      composerHistoryMode = false;
      callRust('steer_turn', [val]);
      break;
    }
    case 'cancel-turn': callRust('cancel_turn'); break;
    case 'resume-last-turn': callRust('resume_last_turn'); break;
    case 'dismiss-stopped-banner': callRust('dismiss_stopped_banner'); break;
    case 'dictate': callRust('dictate'); break;
    case 'pick-attachment': callRust('pick_attachment'); break;
    case 'remove-attachment': callRust('remove_attachment', [btn.getAttribute('data-val') || '']); break;
    case 'pick-slash': callRust('pick_slash_command', [btn.getAttribute('data-val') || '']); break;
    case 'pick-mention': callRust('pick_mention_file', [btn.getAttribute('data-val') || '']); break;
    case 'select-mode': callRust('select_mode', [btn.getAttribute('data-val') || 'build']); break;
    case 'select-model': setProp('modelPickerOpen', false); callRust('select_model', [btn.getAttribute('data-val') || '']); break;
    case 'toggle-free-only': callRust('toggle_free_only'); break;
    case 'select-effort': {
      const inChatEffort = Boolean(btn.closest('.chat-effort-popover'));
      const targetModel = btn.closest('.model-effort-submenu')?.dataset?.targetModel || '';
      const activeModel = (currentState?.models || []).find((m) => m.selected)?.value || '';
      if (!inChatEffort) {
        closeMenus();
        setProp('modelPickerOpen', false);
      }
      if (targetModel && targetModel !== activeModel) {
        callRust('select_model', [targetModel]);
      }
      callRust('select_effort', [btn.getAttribute('data-val') || '']);
      break;
    }
    case 'set-approval': closeMenus(); callRust('set_approval_mode', [btn.getAttribute('data-mode') || 'suggest']); break;
    case 'set-persistent-max-hours': callRust('set_persistent_max_hours', [Number(btn.getAttribute('data-val') ?? 48)]); break;
    case 'toggle-persistent-keep-awake': callRust('set_persistent_keep_awake', [!currentState?.persistentKeepAwake]); break;
    case 'toggle-show-splash-screen': {
      const next = currentState?.showSplashScreen === false;
      try {
        window.localStorage?.setItem('wiggle.showSplashScreen', next ? '1' : '0');
      } catch {}
      callRust('set_show_splash_screen', [next]);
      break;
    }
    case 'persistent-pause-toggle': callRust('persistent_pause_toggle'); break;
    case 'persistent-stop': callRust('persistent_stop'); break;
    case 'persistent-resume': callRust('persistent_resume'); break;
    case 'persistent-open-ledger': callRust('persistent_open_ledger'); break;
    case 'toggle-block': {
      const id = btn.getAttribute('data-id') || '';
      recentToggleKey = `block:${id}`;
      recentToggleAt = Date.now();
      callRust('toggle_block', [id]);
      break;
    }
    case 'toggle-turn-group': {
      const tid = Number(btn.getAttribute('data-turn'));
      if (Number.isFinite(tid) && tid > 0) {
        recentToggleKey = `turn:${tid}`;
        recentToggleAt = Date.now();
        callRust('toggle_turn_group', [tid]);
      } else {
        const acts = btn.closest('.acts');
        if (acts) {
          acts.classList.toggle('is-open');
          const caret = acts.querySelector('.acts-caret');
          if (caret) caret.classList.toggle('open', acts.classList.contains('is-open'));
          const list = acts.querySelector('.acts-list');
          if (list) list.hidden = !acts.classList.contains('is-open');
        }
      }
      break;
    }
    case 'copy-text': {
      callRust('copy_text', [btn.getAttribute('data-text') || '']);
      btn.classList.add('is-copied');
      const prevLabel = btn.classList.contains('md-copy') ? btn.textContent : null;
      if (prevLabel !== null) btn.textContent = 'Copied';
      clearTimeout(btn._copyTimer);
      btn._copyTimer = setTimeout(() => {
        btn.classList.remove('is-copied');
        if (prevLabel !== null && btn.isConnected) btn.textContent = prevLabel;
      }, 1200);
      break;
    }
    case 'thumbs': callRust('thumbs_feedback', [btn.getAttribute('data-id') || '', Number(btn.getAttribute('data-vote'))]); break;
    case 'fork-turn': callRust('fork_from_turn', [Number(btn.getAttribute('data-turn'))]); break;
    case 'edit-user': {
      const turnId = Number(btn.getAttribute('data-turn') || 0);
      callRust('edit_user_message', turnId > 0 ? [btn.getAttribute('data-text') || '', turnId] : [btn.getAttribute('data-text') || '']);
      break;
    }
    case 'revert-turn': callRust('revert_turn', [Number(btn.getAttribute('data-turn'))]); break;
    case 'promote-queue': callRust('promote_queued_turn', [Number(btn.getAttribute('data-idx'))]); break;
    case 'remove-queue': callRust('remove_queued_turn', [Number(btn.getAttribute('data-idx'))]); break;
    case 'perm-once': callRust('allow_permission'); break;
    case 'perm-always': callRust('allow_always_permission'); break;
    case 'perm-reject': callRust('reject_permission'); break;
    case 'answer-perm-opt': callRust('answer_permission_option', [btn.getAttribute('data-opt') || '']); break;
    case 'answer-perm-text': {
      const inp = document.getElementById('perm-text-input');
      const ans = inp ? inp.value : (localDrafts['perm-text-input'] || '');
      localDrafts['perm-text-input'] = '';
      if (ans.trim()) callRust('answer_permission_text', [ans]);
      break;
    }
    case 'scroll-bottom': {
      scrollTranscriptToBottom(true);
      patchRegion('scroll-bottom-slot', '');
      break;
    }
    case 'open-dir-entry':
      callRust('open_dir_entry', [btn.getAttribute('data-path') || '', btn.getAttribute('data-folder') === '1']);
      break;
    case 'navigate-dir-up': callRust('navigate_dir_up'); break;
    case 'toggle-new-file': setProp('newFileOpen', !currentState.newFileOpen); break;
    case 'submit-new-file': {
      const inp = document.getElementById('new-file-input');
      callRust('create_file', [inp ? inp.value : '']);
      break;
    }
    case 'attach-preview-file': callRust('attach_preview_file'); break;
    case 'close-file-preview': callRust('close_file_preview'); break;
    case 'open-in-explorer': callRust('open_in_explorer', [btn.getAttribute('data-path') || '']); break;
    case 'open-workspace-html': callRust('open_workspace_html', [btn.getAttribute('data-path') || '']); break;
    case 'open-external': {
      const u = (btn.getAttribute('data-path') || '').trim();
      if (isSafeExternalUrl(u)) callRust('open_external', [u]);
      break;
    }
    case 'browser-go': {
      const inp = document.getElementById('local-browser-url');
      navigateLocalBrowser(inp ? inp.value : localBrowser.input);
      break;
    }
    case 'browser-google-search': {
      const inp = document.getElementById('local-browser-google-q');
      const q = (inp ? inp.value : '').trim();
      navigateLocalBrowser(q ? `https://www.google.com/search?q=${encodeURIComponent(q)}` : 'https://www.google.com');
      break;
    }
    case 'browser-open-url': {
      navigateLocalBrowser(btn.getAttribute('data-url') || '');
      break;
    }
    case 'browser-back': {
      callRust('browser_back');
      break;
    }
    case 'browser-forward': {
      callRust('browser_forward');
      break;
    }
    case 'browser-reload': {
      callRust('browser_reload');
      break;
    }
    case 'browser-home': {
      navigateLocalBrowser('');
      break;
    }
    case 'browser-devtools': {
      callRust('browser_open_devtools');
      break;
    }
    case 'browser-toggle-mobile': {
      localBrowser.mobile = !localBrowser.mobile;
      if (currentState) syncLocalBrowserDom(currentState);
      break;
    }
    case 'browser-open-external': {
      if (localBrowser.url && isSafeExternalUrl(localBrowser.url)) {
        callRust('open_external', [localBrowser.url]);
      }
      break;
    }
    case 'configure-ai-browser-mcp': {
      callRust('configure_ai_browser_mcp', [btn.getAttribute('data-kind') || 'playwright']);
      break;
    }
    case 'run-shell':
    case 'pty-send': {
      const inp = document.getElementById('terminal-cmd-input');
      if (inp) {
        const line = inp.value;
        if (line.trim()) {
          if (shellCmdHistory[shellCmdHistory.length - 1] !== line) shellCmdHistory.push(line);
          shellCmdIdx = shellCmdHistory.length;
        }
        callRust('pty_input', [line]);
        inp.value = '';
        localDrafts['terminal-cmd-input'] = '';
      }
      break;
    }
    case 'pty-ctrl-c': callRust('pty_ctrl_c'); break;
    case 'pty-restart': callRust('pty_restart'); break;
    case 'pty-quote': callRust('pty_quote'); break;
    case 'pty-clear':
    case 'clear-terminal': callRust('pty_clear'); callRust('clear_terminal'); break;
    case 'stop-shell': callRust('stop_shell'); break;
    case 'refresh-changes': callRust('refresh_changes'); break;
    case 'toggle-changed-file': {
      const p = btn.getAttribute('data-path') || '';
      recentToggleKey = `chg:${p}`;
      recentToggleAt = Date.now();
      callRust('toggle_changed_file', [p]);
      break;
    }
    case 'toggle-diff-split-view': callRust('toggle_diff_split_view'); break;
    case 'stage-file': callRust('stage_file', [btn.getAttribute('data-path') || '', btn.getAttribute('data-stage') === '1']); break;
    case 'discard-file': callRust('discard_file', [btn.getAttribute('data-path') || '']); break;
    case 'commit-staged': {
      const inp = document.getElementById('git-commit-input');
      const msg = inp ? inp.value : (localDrafts['git-commit-input'] || '');
      if (msg.trim()) {
        localDrafts['git-commit-input'] = '';
        if (inp) inp.value = '';
        callRust('commit_staged', [msg]);
      }
      break;
    }
    case 'start-diff-comment':
      setProp('diffCommentTarget', btn.getAttribute('data-target') || '');
      break;
    case 'cancel-diff-comment':
      setProp('diffCommentTarget', '');
      setProp('diffCommentDraft', '');
      break;
    case 'save-diff-comment': {
      const draft = document.getElementById('diff-comment-draft-input')?.value || '';
      callRust('add_diff_comment', [currentState.diffCommentTarget || '', draft]);
      break;
    }
    case 'remove-diff-comment': callRust('remove_diff_comment', [btn.getAttribute('data-target') || '']); break;
    case 'toggle-session-pause': callRust('toggle_session_pause'); break;
    case 'insert-skill': callRust('insert_skill', [btn.getAttribute('data-name') || '']); break;
    case 'insert-skill-close':
      setProp('settingsOpen', false);
      callRust('insert_skill', [btn.getAttribute('data-name') || '']);
      break;
    case 'select-palette': callRust('select_palette', [btn.getAttribute('data-val') || 'wiggle']); break;
    case 'toggle-auto-compact': callRust('set_auto_compact', [!currentState.autoCompact]); break;
    case 'set-auto-compact-threshold': callRust('set_auto_compact_threshold', [Number(btn.getAttribute('data-val')) || 80]); break;
    case 'toggle-turn-completion-badge': callRust('set_turn_completion_badge', [!currentState.turnCompletionBadge]); break;
    case 'toggle-desktop-notifications': callRust('set_desktop_notifications', [!currentState.desktopNotifications]); break;
    case 'mark-notifications-read': callRust('mark_notifications_read'); break;
    case 'clear-notifications': callRust('clear_notifications'); break;
    case 'settings-checkout-new-branch': {
      const inp = document.getElementById('settings-new-branch-input');
      const b = inp ? inp.value : (localDrafts['settings-new-branch-input'] || '');
      if (b.trim()) {
        localDrafts['settings-new-branch-input'] = '';
        if (inp) inp.value = '';
        callRust('checkout_new_branch', [b]);
      }
      break;
    }
    case 'settings-create-worktree': {
      const inp = document.getElementById('settings-new-worktree-input');
      const w = inp ? inp.value : (localDrafts['settings-new-worktree-input'] || '');
      localDrafts['settings-new-worktree-input'] = '';
      if (inp) inp.value = '';
      callRust('create_worktree', [w]);
      break;
    }
    case 'save-repo-instructions': {
      const f = document.getElementById('repo-instructions-file')?.value || 'WIGGLE.md';
      const body = document.getElementById('repo-instructions-editor')?.value || '';
      callRust('save_repo_instructions', [f, body]);
      break;
    }
    case 'open-app-folder': callRust('open_app_folder', [btn.getAttribute('data-kind') || 'config']); break;
    case 'toggle-compact-density': callRust('set_density_compact', [!currentState.isCompact]); break;
    case 'toggle-high-contrast': callRust('set_high_contrast', [!currentState.isHighContrast]); break;
    case 'launch-auth-login': callRust('launch_auth_login'); break;
    case 'refresh-providers': callRust('refresh_providers'); break;
    case 'save-api-key': {
      const p = document.getElementById('api-provider-input')?.value || '';
      const k = document.getElementById('api-key-input')?.value || '';
      callRust('save_api_key', [p, k]);
      break;
    }
    case 'add-mcp-server': {
      const n = document.getElementById('mcp-name-input')?.value || '';
      const t = document.getElementById('mcp-transport-select')?.value || 'remote';
      const u = document.getElementById('mcp-url-input')?.value || '';
      callRust('add_mcp_server_typed', [n, t, u]);
      break;
    }
    case 'toggle-mcp':
      callRust('toggle_mcp_server', [btn.getAttribute('data-name') || '', btn.getAttribute('data-enabled') === '1']);
      break;
    case 'remove-mcp': callRust('remove_mcp_server', [btn.getAttribute('data-name') || '']); break;
    case 'refresh-mcp': callRust('refresh_mcp'); break;
    case 'create-skill': {
      const n = document.getElementById('skill-name-input')?.value || '';
      const d = document.getElementById('skill-desc-input')?.value || '';
      const b = document.getElementById('skill-body-input')?.value || '';
      callRust('create_skill', [n, d, b]);
      break;
    }
    default: break;
  }
});

document.addEventListener('toggle', (e) => {
  const det = e.target;
  if (!(det instanceof HTMLDetailsElement) || !det.classList.contains('act-subgroup')) return;
  if (det._programmaticOpen !== undefined && det.open === det._programmaticOpen) {
    det._programmaticOpen = undefined;
    return;
  }
  det._programmaticOpen = undefined;
  const acts = det.closest('.acts');
  const turnKey = getTurnKey(acts, 0);
  const list = det.parentElement;
  const idx = list ? Array.from(list.children).indexOf(det) : 0;
  const key = getSubgroupKey(det, turnKey, idx);
  rememberSubgroupOverride(key, det.open);
}, true);

document.addEventListener('change', (e) => {
  const el = e.target;
  if (el.getAttribute('data-action') === 'checkout-branch') {
    closeMenus();
    callRust('checkout_branch', [el.value]);
  } else if (el.id === 'mcp-transport-select') {
    callRust('set_new_mcp_transport', [el.value]);
  } else if (el.id === 'repo-instructions-file') {
    setProp('repoInstructionsFile', el.value, true);
  }
});

document.addEventListener('input', (e) => {
  const el = e.target;
  switch (el.id) {
    case 'composer-input':
      composerHistoryMode = false;
      if (composerHintText && el.value.trim() !== '!') {
        showComposerHint('');
      }
      autoResizeComposer(el);
      callRust('composer_edited', [el.value]);
      break;
    case 'sidebar-query-input':
      callRust('query_changed', [el.value]);
      break;
    case 'model-query-input':
      callRust('model_query_changed', [el.value]);
      break;
    case 'file-filter-input':
      callRust('file_filter_changed', [el.value]);
      break;
    case 'changes-filter-input':
      callRust('changes_filter_changed', [el.value]);
      break;
    case 'settings-search-input':
      settingsSearchQuery = el.value;
      callRust('search_settings', [el.value]);
      if (currentState) render(currentState);
      break;
    case 'cmdk-search-input':
      cmdkQuery = el.value;
      cmdkIdx = 0;
      if (currentState) render(currentState);
      break;
    case 'repo-instructions-editor':
      setProp('repoInstructionsPreview', el.value, true);
      break;
    case 'git-commit-input':
    case 'local-new-worktree-input':
    case 'local-new-branch-input':
    case 'settings-new-branch-input':
    case 'settings-new-worktree-input':
    case 'perm-text-input':
      localDrafts[el.id] = el.value;
      break;
    case 'new-file-input':
      setProp('newFileName', el.value, true);
      break;
    case 'new-project-name': {
      setProp('newProjectName', el.value, true);
      const createBtn = document.getElementById('new-project-create-btn');
      if (createBtn) {
        const ready = Boolean(el.value.trim() || (currentState?.newProjectFolder || '').trim());
        createBtn.classList.toggle('is-ready', ready);
        if (ready) createBtn.removeAttribute('aria-disabled');
        else createBtn.setAttribute('aria-disabled', 'true');
      }
      break;
    }
    case 'diff-comment-draft-input':
      setProp('diffCommentDraft', el.value, true);
      break;
    case 'api-provider-input':
      setProp('apiProviderId', el.value, true);
      break;
    case 'api-key-input':
      setProp('apiKeyValue', el.value, true);
      break;
    case 'mcp-name-input':
      setProp('newMcpName', el.value, true);
      break;
    case 'mcp-url-input':
      setProp('newMcpUrl', el.value, true);
      break;
    case 'skill-name-input':
      setProp('newSkillName', el.value, true);
      break;
    case 'skill-desc-input':
      setProp('newSkillDesc', el.value, true);
      break;
    case 'skill-body-input':
      setProp('newSkillBody', el.value, true);
      break;
    case 'terminal-cmd-input':
      localDrafts[el.id] = el.value;
      setProp('shellInput', el.value, true);
      break;
    case 'local-browser-url':
      localBrowser.input = el.value;
      localDrafts[el.id] = el.value;
      break;
    default:
      break;
  }
});

document.addEventListener('focusout', (e) => {
  if (isPatchingDom) return;
  const el = e.target;
  if (el.id === 'sidebar-rename-input') {
    if (skipBlurCommit) {
      skipBlurCommit = false;
      return;
    }
    const id = Number(el.getAttribute('data-id'));
    if (currentState?.renamingId === id) {
      callRust('commit_rename', [id, el.value]);
    }
  }
});

document.addEventListener('paste', (e) => {
  const el = e.target;
  if (!el || el.id !== 'composer-input') return;
  const items = Array.from(e.clipboardData?.items || []);
  for (const it of items) {
    if (it.type && it.type.startsWith('image/')) {
      const file = it.getAsFile();
      if (!file) continue;
      e.preventDefault();
      const reader = new FileReader();
      reader.onload = () => {
        if (typeof reader.result === 'string') {
          callRust('attach_pasted_image', [file.name || 'clipboard.png', reader.result]);
        }
      };
      reader.readAsDataURL(file);
      return;
    }
  }
});

document.addEventListener('dragstart', (e) => {
  const row = e.target.closest('.file-row');
  if (!row) return;
  const path = row.getAttribute('data-path') || '';
  if (path && e.dataTransfer) {
    e.dataTransfer.setData('text/plain', path);
  }
});

document.addEventListener('dragover', (e) => {
  if (e.target.closest('.composer, .chat-pane')) {
    e.preventDefault();
  }
});

function isDroppedTextFile(file) {
  const mime = String(file?.type || '').toLowerCase();
  if (mime.startsWith('text/')) return true;
  if (/^(application\/(json|xml|javascript|x-javascript|typescript|yaml|x-yaml|toml|csv|sql)|image\/svg\+xml)$/.test(mime)) return true;
  const name = String(file?.name || '').toLowerCase();
  return /\.(txt|md|markdown|csv|tsv|json|jsonl|xml|svg|yaml|yml|toml|ini|cfg|conf|env|log|rs|js|mjs|cjs|ts|tsx|jsx|py|go|java|kt|c|h|cc|cpp|hpp|cs|rb|php|sh|bash|ps1|bat|cmd|html?|css|scss|less|sql|graphql|mmd)$/.test(name);
}

document.addEventListener('drop', (e) => {
  if (!e.target.closest('.composer, .chat-pane')) return;
  const files = Array.from(e.dataTransfer?.files || []);
  if (files.length) {
    e.preventDefault();
    for (const file of files) {
      if (file.type && file.type.startsWith('image/')) {
        const reader = new FileReader();
        reader.onload = () => {
          if (typeof reader.result === 'string') {
            callRust('attach_pasted_image', [file.name || 'dropped.png', reader.result]);
          }
        };
        reader.readAsDataURL(file);
      } else if (file.path) {
        // Desktop drag-and-drop validates native path without stripping @ from composer.
        callRust('attach_dropped_file', [file.path]);
      } else if (file.size <= 512 * 1024 && isDroppedTextFile(file)) {
        // WebView2 fallback: only read known text MIME/extensions as a read-only snippet.
        const reader = new FileReader();
        reader.onload = () => {
          if (typeof reader.result === 'string') {
            const box = document.getElementById('composer-input');
            const prev = box ? box.value : (currentState?.composer || '');
            const snippet = `\n\n--- Attached copy: ${file.name || 'file'} (copy, not the live file) ---\n${reader.result}\n`;
            prefillComposerAndFocus((prev + snippet).trimStart());
          }
        };
        reader.readAsText(file);
      } else {
        showComposerHint('Use the paperclip button to attach binary or large files.', 3200);
      }
    }
    return;
  }
  const rel = e.dataTransfer?.getData('text/plain') || '';
  if (rel && !rel.includes('\n')) {
    e.preventDefault();
    callRust('pick_mention_file', [rel]);
  }
});

function autoResizeComposer(el) {
  if (!el) return;
  el.style.height = 'auto';
  const nextH = Math.min(180, Math.max(46, el.scrollHeight));
  el.style.height = `${nextH}px`;
}

document.addEventListener('keydown', (e) => {
  const el = e.target;
  if (el.classList?.contains('artifact-inline-card') && (e.key === 'Enter' || e.key === ' ')) {
    e.preventDefault();
    el.click();
    return;
  }
  if (el.classList?.contains('sidebar-thread') && (e.key === 'Enter' || e.key === ' ')) {
    e.preventDefault();
    callRust('select_session', [Number(el.getAttribute('data-id'))]);
    return;
  }
  if (el.classList?.contains('sidebar-project-head') && (e.key === 'Enter' || e.key === ' ')) {
    e.preventDefault();
    callRust('toggle_project_expand', [el.getAttribute('data-path') || '']);
    return;
  }
  if (el.id === 'composer-input') {
    const slashItems = currentState?.slashMenuOpen ? (currentState.slashCommands || []) : [];
    const mentionItems = currentState?.mentionMenuOpen ? (currentState.mentionFiles || []) : [];
    if (slashItems.length) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        slashSelIdx = (slashSelIdx + 1) % slashItems.length;
        render(currentState);
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        slashSelIdx = (slashSelIdx - 1 + slashItems.length) % slashItems.length;
        render(currentState);
        return;
      }
      if ((e.key === 'Tab' || e.key === 'Enter') && !e.shiftKey) {
        e.preventDefault();
        const picked = slashItems[slashSelIdx] || slashItems[0];
        if (picked) callRust('pick_slash_command', [picked.value]);
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        setProp('slashMenuOpen', false);
        return;
      }
    }
    if (mentionItems.length) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        mentionSelIdx = (mentionSelIdx + 1) % mentionItems.length;
        render(currentState);
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        mentionSelIdx = (mentionSelIdx - 1 + mentionItems.length) % mentionItems.length;
        render(currentState);
        return;
      }
      if ((e.key === 'Tab' || e.key === 'Enter') && !e.shiftKey) {
        e.preventDefault();
        const picked = mentionItems[mentionSelIdx] || mentionItems[0];
        if (picked) callRust('pick_mention_file', [picked.value]);
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        setProp('mentionMenuOpen', false);
        return;
      }
    }
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      submitComposerValue(el.value);
      return;
    }
    const atTop = el.selectionStart === 0 && el.selectionEnd === 0;
    const atEnd = el.selectionStart === el.value.length && el.selectionEnd === el.value.length;
    if (e.key === 'ArrowUp' && (composerHistoryMode || atTop || !el.value)) {
      e.preventDefault();
      composerHistoryMode = true;
      callRust('prompt_history', [-1]);
      return;
    }
    if (e.key === 'ArrowDown' && (composerHistoryMode || atEnd || !el.value)) {
      e.preventDefault();
      composerHistoryMode = true;
      callRust('prompt_history', [1]);
      return;
    }
  } else if (el.id === 'terminal-cmd-input') {
    if (e.key === 'Enter') {
      e.preventDefault();
      const line = el.value;
      if (line.trim()) {
        if (shellCmdHistory[shellCmdHistory.length - 1] !== line) shellCmdHistory.push(line);
        shellCmdIdx = shellCmdHistory.length;
      }
      callRust('pty_input', [line]);
      el.value = '';
      localDrafts['terminal-cmd-input'] = '';
      return;
    }
    if (e.key === 'ArrowUp' && shellCmdHistory.length) {
      e.preventDefault();
      if (shellCmdIdx > 0) shellCmdIdx -= 1;
      el.value = shellCmdHistory[shellCmdIdx] || '';
      localDrafts['terminal-cmd-input'] = el.value;
      return;
    }
    if (e.key === 'ArrowDown' && shellCmdHistory.length) {
      e.preventDefault();
      if (shellCmdIdx < shellCmdHistory.length) shellCmdIdx += 1;
      el.value = shellCmdHistory[shellCmdIdx] || '';
      localDrafts['terminal-cmd-input'] = el.value;
      return;
    }
  } else if (el.id === 'new-file-input') {
    if (e.key === 'Enter') {
      e.preventDefault();
      callRust('create_file', [el.value]);
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      setProp('newFileOpen', false);
      return;
    }
  } else if (el.id === 'new-project-name') {
    if (e.key === 'Enter') {
      e.preventDefault();
      const createBtn = document.querySelector('[data-action="create-new-project"]');
      if (createBtn) createBtn.click();
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      setProp('newProjectOpen', false);
      callRust('cancel_new_project');
      return;
    }
  } else if (el.id === 'cmdk-search-input') {
    const items = buildCmdkItems(currentState, cmdkQuery);
    if (e.key === 'ArrowDown' && items.length) {
      e.preventDefault();
      cmdkIdx = (cmdkIdx + 1) % items.length;
      if (currentState) render(currentState);
      return;
    }
    if (e.key === 'ArrowUp' && items.length) {
      e.preventDefault();
      cmdkIdx = (cmdkIdx - 1 + items.length) % items.length;
      if (currentState) render(currentState);
      return;
    }
    if (e.key === 'Enter' && items.length) {
      e.preventDefault();
      const item = items[cmdkIdx];
      closeMenus();
      cmdkQuery = '';
      if (item && item.run) item.run();
      if (currentState) render(currentState);
      return;
    }
  } else if (el.id === 'local-browser-url' && e.key === 'Enter') {
    e.preventDefault();
    navigateLocalBrowser(el.value);
    return;
  } else if (el.id === 'local-browser-google-q' && e.key === 'Enter') {
    e.preventDefault();
    const q = el.value.trim();
    navigateLocalBrowser(q ? `https://www.google.com/search?q=${encodeURIComponent(q)}` : 'https://www.google.com');
    return;
  } else if (el.id === 'git-commit-input' && e.key === 'Enter') {
    e.preventDefault();
    const msg = el.value;
    if (msg.trim()) {
      localDrafts['git-commit-input'] = '';
      el.value = '';
      callRust('commit_staged', [msg]);
    }
    return;
  } else if (el.id === 'perm-text-input' && e.key === 'Enter') {
    e.preventDefault();
    const ans = el.value;
    if (ans.trim()) {
      localDrafts['perm-text-input'] = '';
      el.value = '';
      callRust('answer_permission_text', [ans]);
    }
    return;
  } else if (el.id === 'sidebar-rename-input') {
    if (e.key === 'Enter') {
      e.preventDefault();
      skipBlurCommit = true;
      callRust('commit_rename', [Number(el.getAttribute('data-id')), el.value]);
      return;
    }
    if (e.key === 'Escape') {
      skipBlurCommit = true;
      callRust('begin_rename', [-1]);
      return;
    }
  }

  if (e.ctrlKey || e.metaKey) {
    const k = e.key.toLowerCase();
    if (k === 't') { e.preventDefault(); callRust('new_tab'); }
    else if (k === 'w') { e.preventDefault(); callRust('close_active_tab'); }
    else if (k === 'n') { e.preventDefault(); callRust('new_session'); }
    else if (k === 'o') { e.preventDefault(); setProp('projectPickerOpen', true); }
    else if (k === 'b') { e.preventDefault(); if (currentState) setProp('sidebarOpen', !currentState.sidebarOpen); }
    else if (k === 'k') {
      e.preventDefault();
      localPop = { ...localPop, cmdk: !localPop.cmdk, threadMenu: false, manageMenu: false, localMenu: false, bellMenu: false, accountMenu: false, contextMenu: false };
      cmdkQuery = '';
      cmdkIdx = 0;
      if (currentState) render(currentState);
    }
    else if (k === '\\' || k === 'j') { e.preventDefault(); callRust('toggle_aux_panel'); }
    else if (k === '/') { e.preventDefault(); document.getElementById('composer-input')?.focus(); }
  } else if (e.key === 'Escape') {
    const hadPop = Object.values(localPop).some(Boolean);
    closeMenus();
    if (sidebarSearchOpen) {
      sidebarSearchOpen = false;
      callRust('query_changed', ['']);
    }
    if ((hadPop || sidebarSearchOpen) && currentState) {
      render(currentState);
    }
    setProp('settingsOpen', false);
    setProp('projectPickerOpen', false);
    setProp('helpModalOpen', false);
    setProp('newProjectOpen', false);
    callRust('cancel_new_project');
    setProp('deleteConfirmOpen', false);
    if (currentState?.updateModalOpen && currentState?.updateStatus !== 'installing') {
      callRust('dismiss_update_modal');
    }
    if (currentState?.attachmentPreviewOpen) {
      callRust('close_attachment_preview', []);
      setProp('attachmentPreviewOpen', false);
    }
    setProp('modelPickerOpen', false);
    setProp('slashMenuOpen', false);
    setProp('mentionMenuOpen', false);
  }
});

document.addEventListener('scroll', (e) => {
  if (e.target && e.target.id === 'transcript-messages') {
    if (Date.now() < programmaticScrollUntil) return;
    const el = e.target;
    const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
    const nextPinned = dist < 44;
    if (nextPinned !== transcriptPinnedBottom) {
      transcriptPinnedBottom = nextPinned;
      const scrollBottomHtml = !transcriptPinnedBottom
        ? `<div class="scroll-bottom-anchor"><button type="button" class="scroll-bottom-btn" data-action="scroll-bottom" title="Jump to latest">${icon('chevronDown')}</button></div>`
        : '';
      patchRegion('scroll-bottom-slot', scrollBottomHtml);
    }
  }
}, true);

// Keep native Chromium child WebView synced cleanly with splash visibility & reveal choreography
window.addEventListener('wiggle-splash-start', () => {
  if (currentState) syncNativeBrowserBounds(currentState);
});
window.addEventListener('wiggle-splash-open-start', () => {
  if (currentState && (!currentState.items || !currentState.items.length) && !currentState.settingsOpen) {
    const home = document.querySelector('.studio-home-inner');
    if (home) {
      staggerReveal(home, '.studio-hub-clock-row, .studio-hub-greeting, .studio-composer-dock, .studio-intent-pill, .studio-recent-row', 32, 8);
    }
  }
});
window.addEventListener('wiggle-splash-done', () => {
  if (currentState) {
    syncNativeBrowserBounds(currentState);
  }
  const comp = document.getElementById('composer-input');
  if (comp && currentState && (!currentState.items || !currentState.items.length) && !currentState.settingsOpen) {
    comp.focus();
  }
});

// Live hub clock update without triggering a full DOM pass
setInterval(() => {
  const hmEl = document.getElementById('studio-clock-hm');
  const ampmEl = document.getElementById('studio-clock-ampm');
  if (!hmEl && !ampmEl) return;
  const { hm, meridiem } = getHubClockInfo();
  if (hmEl && hmEl.textContent !== hm) hmEl.textContent = hm;
  if (ampmEl && ampmEl.textContent !== meridiem) ampmEl.textContent = meridiem;
}, 15000);

// Signal Rust WebView host that ESM UI is ready to receive initial UiSnapshot.
ipc('ready');
