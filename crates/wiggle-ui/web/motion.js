// GPU-composited Morph + Blur motion engine v2 for Tervixa Wiggle Studio.
// Provides spring-tuned FLIP layout transitions, liquid shared-pill morphing,
// bounded exit ghost snapshots, origin-aware blur popovers, clip-path modals,
// staggered choreography, and strict prefers-reduced-motion safety.

const EASING_SPRING = 'cubic-bezier(0.16, 1, 0.3, 1)';
const EASING_MORPH = 'cubic-bezier(0.22, 1, 0.36, 1)';
const EASING_EXIT = 'cubic-bezier(0.32, 0.72, 0, 1)';
const EASING_BOUNCE = 'cubic-bezier(0.34, 1.36, 0.64, 1)';

const MAX_ACTIVE_GHOSTS = 5;

const activeExitTimers = new WeakMap();
const activeElementAnims = new WeakMap();
const pillRectCache = new Map();
const flipRectCache = new Map();
let lastTriggerRect = null;
let exitLayerEl = null;

export function prefersReducedMotion() {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

function cancelActiveAnim(el) {
  if (!el) return;
  const prev = activeElementAnims.get(el);
  if (prev) {
    try {
      prev.cancel();
    } catch {
      // ignore cancelled/finished animations
    }
    activeElementAnims.delete(el);
  }
}

function trackAnim(el, anim) {
  if (!el || !anim) return anim;
  activeElementAnims.set(el, anim);
  const clear = () => {
    if (activeElementAnims.get(el) === anim) {
      activeElementAnims.delete(el);
    }
  };
  anim.onfinish = clear;
  anim.oncancel = clear;
  return anim;
}

function ensureExitLayer() {
  if (exitLayerEl && document.body.contains(exitLayerEl)) return exitLayerEl;
  exitLayerEl = document.createElement('div');
  exitLayerEl.className = 'motion-exit-layer';
  exitLayerEl.setAttribute('aria-hidden', 'true');
  document.body.appendChild(exitLayerEl);
  return exitLayerEl;
}

function pruneExcessGhosts(layer) {
  while (layer.children.length >= MAX_ACTIVE_GHOSTS) {
    const oldest = layer.firstElementChild;
    if (!oldest) break;
    const prevTimer = activeExitTimers.get(oldest);
    if (prevTimer) clearTimeout(prevTimer);
    oldest.remove();
  }
}

function scrubCloneIds(node) {
  if (node.removeAttribute) {
    node.removeAttribute('id');
    node.removeAttribute('autofocus');
    node.setAttribute('aria-hidden', 'true');
    if ('tabIndex' in node) node.tabIndex = -1;
  }
  const withIds = node.querySelectorAll ? node.querySelectorAll('[id]') : [];
  for (const el of withIds) {
    el.removeAttribute('id');
    el.removeAttribute('autofocus');
  }
}

function syncScrollOffsets(srcRoot, cloneRoot) {
  const srcScrolls = srcRoot.querySelectorAll('*');
  const cloneScrolls = cloneRoot.querySelectorAll('*');
  if (srcScrolls.length !== cloneScrolls.length) return;
  for (let i = 0; i < srcScrolls.length; i++) {
    const s = srcScrolls[i];
    if (s.scrollTop > 0) cloneScrolls[i].scrollTop = s.scrollTop;
    if (s.scrollLeft > 0) cloneScrolls[i].scrollLeft = s.scrollLeft;
  }
}

/**
 * Snapshot a soon-to-be-replaced/removed element into a fixed pointer-events:none
 * ghost layer and animate it out with optical blur + spatial morph transform.
 */
export function spawnExitGhost(sourceEl, variant = 'screen-fade', customDurationMs = 0) {
  if (!sourceEl || prefersReducedMotion()) return null;
  const rect = sourceEl.getBoundingClientRect();
  if (rect.width < 2 || rect.height < 2) return null;

  const layer = ensureExitLayer();
  pruneExcessGhosts(layer);

  const ghost = sourceEl.cloneNode(true);
  scrubCloneIds(ghost);
  syncScrollOffsets(sourceEl, ghost);

  ghost.classList.add('motion-exit-ghost', `motion-exit-${variant}`);
  ghost.style.position = 'fixed';
  ghost.style.left = `${rect.left}px`;
  ghost.style.top = `${rect.top}px`;
  ghost.style.width = `${rect.width}px`;
  ghost.style.height = `${rect.height}px`;
  ghost.style.margin = '0';
  ghost.style.pointerEvents = 'none';
  ghost.style.animation = 'none';
  if (variant !== 'modal-backdrop') {
    ghost.style.contain = 'layout style paint';
  }

  // Preserve trigger origin for popover exits if present
  const ox = sourceEl.style.getPropertyValue('--origin-x');
  const oy = sourceEl.style.getPropertyValue('--origin-y');
  if (ox) {
    ghost.style.setProperty('--origin-x', ox);
    ghost.style.transformOrigin = `${ox} ${oy || '50%'}`;
  }
  if (oy) ghost.style.setProperty('--origin-y', oy);

  layer.appendChild(ghost);

  const defaultDurs = {
    'screen-fade': 220,
    'panel-fwd': 195,
    'panel-back': 195,
    'popover': 155,
    'tab-chip': 170,
    'modal-backdrop': 190,
  };
  const dur = customDurationMs || defaultDurs[variant] || 200;

  const cleanup = () => {
    const prevTimer = activeExitTimers.get(ghost);
    if (prevTimer) clearTimeout(prevTimer);
    ghost.remove();
  };

  if (typeof ghost.animate === 'function') {
    const keyframesByVariant = {
      'screen-fade': [
        { opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)', filter: 'blur(0px)' },
        { opacity: 0, transform: 'scale(0.974) translate3d(0, -8px, 0)', filter: 'blur(7px)' },
      ],
      'panel-fwd': [
        { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)', filter: 'blur(0px)' },
        { opacity: 0, transform: 'translate3d(-20px, 0, 0) scale(0.986)', filter: 'blur(6px)' },
      ],
      'panel-back': [
        { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)', filter: 'blur(0px)' },
        { opacity: 0, transform: 'translate3d(20px, 0, 0) scale(0.986)', filter: 'blur(6px)' },
      ],
      'popover': [
        { opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)', filter: 'blur(0px)' },
        { opacity: 0, transform: 'scale(0.9) translate3d(0, -5px, 0)', filter: 'blur(7px)' },
      ],
      'tab-chip': [
        { opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)', filter: 'blur(0px)' },
        { opacity: 0, transform: 'scale(0.78) translate3d(0, 2px, 0)', filter: 'blur(5px)' },
      ],
      'modal-backdrop': [
        { opacity: 1 },
        { opacity: 0 },
      ],
    };
    const hasScrimChild = variant === 'modal-backdrop' && Boolean(ghost.querySelector('.np-modal-scrim'));
    const frames = hasScrimChild
      ? [{ opacity: 1 }, { opacity: 1 }]
      : (keyframesByVariant[variant] || keyframesByVariant['screen-fade']);
    const anim = ghost.animate(frames, { duration: dur, easing: EASING_EXIT, fill: 'forwards' });
    if (variant === 'modal-backdrop') {
      const scrim = ghost.querySelector('.np-modal-scrim');
      if (scrim && typeof scrim.animate === 'function') {
        scrim.style.animation = 'none';
        scrim.animate(
          [{ opacity: 1 }, { opacity: 0 }],
          { duration: dur, easing: EASING_EXIT, fill: 'forwards' }
        );
      }
      const panel = ghost.querySelector('.modal-panel');
      if (panel && typeof panel.animate === 'function') {
        panel.style.animation = 'none';
        panel.animate(
          [
            {
              opacity: 1,
              transform: 'scale(1) translate3d(0, 0, 0)',
            },
            {
              opacity: 0,
              transform: 'scale(0.97) translate3d(0, 6px, 0)',
            },
          ],
          { duration: dur, easing: EASING_EXIT, fill: 'forwards' }
        );
      }
    }
    anim.onfinish = cleanup;
    anim.oncancel = cleanup;
  }

  const timer = setTimeout(cleanup, dur + 50);
  activeExitTimers.set(ghost, timer);
  return ghost;
}

/**
 * Play a GPU morph + blur entrance via Web Animations API, cancelling any
 * in-flight animation on the same element so rapid switches stay glitch-free.
 */
export function playEnterMorph(el, variant = 'screen', customDurationMs = 0) {
  if (!el || prefersReducedMotion() || typeof el.animate !== 'function') return;
  cancelActiveAnim(el);

  const presets = {
    'screen': {
      dur: 310,
      easing: EASING_SPRING,
      frames: [
        { opacity: 0, transform: 'scale(0.976) translate3d(0, 10px, 0)', filter: 'blur(8px)' },
        { opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)', filter: 'blur(0px)' },
      ],
    },
    'panel-fwd': {
      dur: 270,
      easing: EASING_SPRING,
      frames: [
        { opacity: 0, transform: 'translate3d(22px, 0, 0) scale(0.985)', filter: 'blur(7px)' },
        { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)', filter: 'blur(0px)' },
      ],
    },
    'panel-back': {
      dur: 270,
      easing: EASING_SPRING,
      frames: [
        { opacity: 0, transform: 'translate3d(-22px, 0, 0) scale(0.985)', filter: 'blur(7px)' },
        { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)', filter: 'blur(0px)' },
      ],
    },
    'popover': {
      dur: 225,
      easing: EASING_SPRING,
      frames: [
        { opacity: 0, transform: 'scale(0.88) translate3d(0, -6px, 0)', filter: 'blur(8px)' },
        { opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)', filter: 'blur(0px)' },
      ],
    },
    'modal': {
      dur: 135,
      easing: EASING_MORPH,
      frames: [
        {
          opacity: 0,
          transform: 'scale(0.965) translate3d(0, 8px, 0)',
        },
        {
          opacity: 1,
          transform: 'scale(1) translate3d(0, 0, 0)',
        },
      ],
    },
    'msg': {
      dur: 240,
      easing: EASING_SPRING,
      frames: [
        { opacity: 0, transform: 'translate3d(0, 10px, 0) scale(0.985)', filter: 'blur(5px)' },
        { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)', filter: 'blur(0px)' },
      ],
    },
    'tab': {
      dur: 230,
      easing: EASING_BOUNCE,
      frames: [
        { opacity: 0, transform: 'scale(0.82) translate3d(0, 4px, 0)', filter: 'blur(5px)' },
        { opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)', filter: 'blur(0px)' },
      ],
    },
    'drawer': {
      dur: 260,
      easing: EASING_SPRING,
      frames: [
        { opacity: 0, transform: 'translate3d(-10px, 0, 0) scale(0.985)', filter: 'blur(6px)' },
        { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)', filter: 'blur(0px)' },
      ],
    },
  };
  const cfg = presets[variant] || presets.screen;
  const dur = customDurationMs || cfg.dur;
  trackAnim(el, el.animate(cfg.frames, { duration: dur, easing: cfg.easing || EASING_MORPH, fill: 'none' }));
}

export function playBackdropEnter(backdropEl) {
  if (!backdropEl || prefersReducedMotion() || typeof backdropEl.animate !== 'function') return;
  cancelActiveAnim(backdropEl);
  trackAnim(
    backdropEl,
    backdropEl.animate(
      [
        { opacity: 0 },
        { opacity: 1 },
      ],
      { duration: 120, easing: EASING_MORPH, fill: 'both' }
    )
  );
  const panel = backdropEl.querySelector('.modal-panel');
  if (panel) {
    playEnterMorph(panel, 'modal');
    staggerReveal(panel, '.cmdk-item, .project-picker-row', 18, 8);
  }
}

/**
 * Record the bounding rect of the UI element the user just activated so opened
 * popovers scale and unblur directly from their trigger coordinates.
 */
export function recordTriggerOrigin(triggerEl) {
  if (!triggerEl || typeof triggerEl.getBoundingClientRect !== 'function') return;
  const r = triggerEl.getBoundingClientRect();
  if (r.width <= 0 && r.height <= 0) return;
  lastTriggerRect = {
    cx: r.left + r.width / 2,
    cy: r.top + r.height / 2,
    t: performance.now(),
  };
}

export function applyOriginToMenu(menuEl) {
  if (!menuEl) return;
  if (lastTriggerRect && performance.now() - lastTriggerRect.t < 450) {
    const mr = menuEl.getBoundingClientRect();
    if (mr.width > 0 && mr.height > 0) {
      const ox = Math.max(0, Math.min(mr.width, lastTriggerRect.cx - mr.left));
      const oy = Math.max(0, Math.min(mr.height, lastTriggerRect.cy - mr.top));
      menuEl.style.setProperty('--origin-x', `${Math.round(ox)}px`);
      menuEl.style.setProperty('--origin-y', `${Math.round(oy)}px`);
      menuEl.style.transformOrigin = `${Math.round(ox)}px ${Math.round(oy)}px`;
    }
  }
}

/**
 * Shared-element liquid pill/indicator morph across active items in a container.
 * Measures previous active rect under `groupKey`, creates or locates `.morph-pill`,
 * and animates with subtle elastic stretch + optical blur clarity via WAAPI.
 */
export function morphPillGroup(groupKey, containerEl, activeEl, animate = true) {
  if (!containerEl) return;
  const existingPill = containerEl.querySelector(':scope > .morph-pill');

  if (!activeEl) {
    if (existingPill) existingPill.remove();
    pillRectCache.delete(groupKey);
    return;
  }

  const cRect = containerEl.getBoundingClientRect();
  const aRect = activeEl.getBoundingClientRect();
  if (cRect.width <= 0 || aRect.width <= 0) return;

  const target = {
    x: aRect.left - cRect.left + containerEl.scrollLeft,
    y: aRect.top - cRect.top + containerEl.scrollTop,
    w: aRect.width,
    h: aRect.height,
  };

  let pill = existingPill;
  if (!pill) {
    pill = document.createElement('span');
    pill.className = 'morph-pill';
    pill.setAttribute('aria-hidden', 'true');
    containerEl.insertBefore(pill, containerEl.firstChild);
  }

  pill.style.width = `${target.w}px`;
  pill.style.height = `${target.h}px`;
  pill.style.transform = `translate3d(${target.x}px, ${target.y}px, 0)`;

  const prev = pillRectCache.get(groupKey);
  pillRectCache.set(groupKey, target);

  if (
    animate &&
    prev &&
    !prefersReducedMotion() &&
    typeof pill.animate === 'function' &&
    (Math.abs(prev.x - target.x) > 0.5 ||
      Math.abs(prev.y - target.y) > 0.5 ||
      Math.abs(prev.w - target.w) > 0.5 ||
      Math.abs(prev.h - target.h) > 0.5)
  ) {
    cancelActiveAnim(pill);
    const sx = prev.w > 0 ? prev.w / target.w : 1;
    const sy = prev.h > 0 ? prev.h / target.h : 1;
    const dx = prev.x - target.x;
    const dy = prev.y - target.y;
    const midX = target.x + dx * 0.42;
    const midY = target.y + dy * 0.42;
    const midSx = (sx + 1) * 0.5 + (Math.abs(dx) > 12 ? 0.08 : 0);
    const midSy = (sy + 1) * 0.5 - (Math.abs(dx) > 12 ? 0.05 : 0);
    trackAnim(
      pill,
      pill.animate(
        [
          {
            transformOrigin: 'top left',
            transform: `translate3d(${target.x + dx}px, ${target.y + dy}px, 0) scale(${sx}, ${sy})`,
            opacity: 0.92,
            filter: 'blur(0.4px)',
          },
          {
            transformOrigin: 'top left',
            transform: `translate3d(${midX}px, ${midY}px, 0) scale(${midSx}, ${Math.max(0.86, midSy)})`,
            opacity: 1,
            filter: 'blur(1px)',
            offset: 0.45,
          },
          {
            transformOrigin: 'top left',
            transform: `translate3d(${target.x}px, ${target.y}px, 0) scale(1, 1)`,
            opacity: 1,
            filter: 'blur(0px)',
          },
        ],
        { duration: 280, easing: EASING_SPRING, fill: 'none' }
      )
    );
  }
}

/**
 * Snapshot positions of keyed items in a container before a DOM patch.
 */
export function captureFlipGroup(groupKey, containerEl, selector, getKey) {
  if (!containerEl || prefersReducedMotion()) return;
  const map = new Map();
  const els = containerEl.querySelectorAll(selector);
  for (const el of els) {
    const k = getKey(el);
    if (!k) continue;
    map.set(k, { rect: el.getBoundingClientRect(), el });
  }
  flipRectCache.set(groupKey, map);
}

/**
 * After DOM patch, invert position delta and smoothly animate surviving items
 * while running bouncy morph entrance for brand-new items.
 */
export function playFlipGroup(groupKey, containerEl, selector, getKey) {
  const prevMap = flipRectCache.get(groupKey);
  flipRectCache.delete(groupKey);
  if (!containerEl || !prevMap || prefersReducedMotion()) return;

  const els = containerEl.querySelectorAll(selector);
  for (const el of els) {
    const k = getKey(el);
    if (!k) continue;
    const prev = prevMap.get(k);
    if (!prev) {
      playEnterMorph(el, 'tab');
      continue;
    }
    const nextRect = el.getBoundingClientRect();
    const dx = prev.rect.left - nextRect.left;
    const dy = prev.rect.top - nextRect.top;
    if ((Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) && typeof el.animate === 'function') {
      cancelActiveAnim(el);
      trackAnim(
        el,
        el.animate(
          [
            { transform: `translate3d(${dx}px, ${dy}px, 0)` },
            { transform: 'translate3d(0, 0, 0)' },
          ],
          { duration: 245, easing: EASING_SPRING, fill: 'none' }
        )
      );
    }
  }
}

/**
 * Stagger GPU entrance choreography across a list of newly mounted cards, rows, or pills.
 */
export function staggerReveal(containerEl, selector, stepMs = 22, maxItems = 8) {
  if (!containerEl || prefersReducedMotion() || typeof Element.prototype.animate !== 'function') return;
  const items = Array.from(containerEl.querySelectorAll(selector)).slice(0, maxItems);
  items.forEach((el, idx) => {
    cancelActiveAnim(el);
    trackAnim(
      el,
      el.animate(
        [
          { opacity: 0, transform: 'translate3d(0, 8px, 0) scale(0.975)', filter: 'blur(5px)' },
          { opacity: 1, transform: 'translate3d(0, 0, 0) scale(1)', filter: 'blur(0px)' },
        ],
        {
          duration: 255,
          delay: idx * stepMs,
          easing: EASING_SPRING,
          fill: 'backwards',
        }
      )
    );
  });
}

/**
 * Trigger an optical lighting veil transition when switching themes.
 */
export function playThemeMorph(shellEl) {
  if (!shellEl || prefersReducedMotion() || typeof shellEl.animate !== 'function') return;
  cancelActiveAnim(shellEl);
  trackAnim(
    shellEl,
    shellEl.animate(
      [
        { opacity: 0.9, filter: 'blur(5px) saturate(0.92)' },
        { opacity: 1, filter: 'blur(0px) saturate(1)' },
      ],
      { duration: 300, easing: EASING_SPRING, fill: 'none' }
    )
  );
}
