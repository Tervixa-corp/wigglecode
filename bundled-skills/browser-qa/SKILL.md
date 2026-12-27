---
name: browser-qa
description: Verify live web apps and localhost endpoints using Tervixa Wiggle's built-in Browser pane (`wiggle_browser_open`, `wiggle_browser_search`, `wiggle_browser_inspect`, `wiggle_browser_click`, `wiggle_browser_type`, `wiggle_browser_press_key`, `wiggle_browser_hover`, `wiggle_browser_select_option`, `wiggle_browser_scroll`, `wiggle_browser_wait_for`, `wiggle_browser_history`, `wiggle_browser_evaluate`, and the generic `wiggle_browser_actuate`). Shows the animated "Wiggle Ace" cursor, returns `[ref=eN]` DOM snapshots, visible text, dialogs, and console errors.
---

# Browser QA — In-App Browser Tool Playbook

Tervixa Wiggle's built-in `wiggle` MCP server controls the live WebView2 Browser pane and a visible "Wiggle Ace" cursor (gradient arrow, orbit ring, click ripple, typing bubble). Every action returns a fresh snapshot so the user can watch the work side-by-side.

## Core loop

1. `wiggle_browser_open` with an `http://` or `https://` URL (for example `http://localhost:3000`). It shows the Browser pane, waits for the page to load, and returns title, URL, readyState, focused ref, scroll metrics, `[ref=eN]` elements, visible text, dialogs, and console errors.
2. Read the snapshot. Refs are re-assigned on every snapshot. Use `textbox`/`searchbox` refs with `wiggle_browser_type`, and `button`/`link`/`tab` refs with `wiggle_browser_click`.
3. Act with a dedicated tool (below). The response already contains a new snapshot with fresh refs, so call `wiggle_browser_inspect` only when you need telemetry again or the page changed on its own.
4. Repeat until the flow is verified. Fix source defects, reload, and re-check.

## Tool reference

| Tool | Arguments | Notes |
|------|-----------|-------|
| `wiggle_browser_open` | `url`, optional `focus` (default true), `wait_ms` (max 15000) | Only `http://` / `https://`. Waits for load and returns the live snapshot. |
| `wiggle_browser_search` | `query`, optional `engine` (`google` default, `bing`, `duckduckgo`, `brave`), `focus`, `wait_ms` | Runs the search in the Browser pane. Result links carry `[ref=eN]`. |
| `wiggle_browser_inspect` | optional `url`, `max_elements` (5–300, default 140) | Fresh snapshot, console errors, dialogs, scroll, focused element. |
| `wiggle_browser_click` | `ref_id` OR `selector` OR `target_text`; optional `button` (`left`/`right`), `double` | Moves the cursor, shows a ripple, clicks, returns snapshot. |
| `wiggle_browser_type` | `text`; optional `ref_id`/`selector`/`target_text` (omit for focused field), `clear` (default true), `submit` (press Enter) | Native setters + input/change events, so React/Vue inputs update. |
| `wiggle_browser_press_key` | `key` (e.g. `Enter`, `Tab`, `Escape`, `Control+A`), optional target | Emulates Enter submit, Tab focus move, Backspace, arrows, shortcuts. |
| `wiggle_browser_hover` | `ref_id` OR `selector` OR `target_text` | Fires pointer/mouse hover events for menus and tooltips. |
| `wiggle_browser_select_option` | target (`ref_id`/`selector`/`target_text`) + `value` OR `option_label` OR `option_index` | Native `<select>` only. For custom dropdowns: click, inspect, click the option ref. |
| `wiggle_browser_scroll` | optional `direction` (`up`/`down`/`left`/`right`/`top`/`bottom`, default `down`), `amount` px, optional target | Without a target, scrolls the page. |
| `wiggle_browser_wait_for` | any of `text`, `selector`, `url_contains`, optional `timeout_ms` (max 30000) | All given conditions must match. Returns the fresh snapshot. |
| `wiggle_browser_history` | `action`: `back` / `forward` / `reload` | Returns a snapshot after navigating. |
| `wiggle_browser_evaluate` | `expression` | Returns a JSON value. Return a plain value; Promises are not awaited. |
| `wiggle_browser_actuate` | `action`: `click`/`type`/`press`/`hover`/`select`/`scroll`/`eval`/`check`/`uncheck` + target fields | Generic fallback; `check`/`uncheck` handle checkboxes, radios, and ARIA switches. |

## Rules and troubleshooting

- Refs (`e1`, `e2`, ...) expire on the next snapshot. `Element ref "eN" was not found` means the page changed: call `wiggle_browser_inspect` and use the new refs.
- Target selectors, refs, or visible text. If a selector is fragile, prefer `target_text` or a fresh ref.
- After a click that navigates, trust the returned snapshot (it waits for the new page).
- Console errors and alerts/confirm/prompt dialogs are captured and shown under `Console Errors:` and `Dialogs:`.
- If a page cannot load (network or DNS error), `wiggle_browser_open` returns an error with the browser error page text.
- Browser tools never accept `file://` or other schemes, and Chat mode blocks all browser actions — use Code mode.
- Report only observed URLs, statuses, refs, console errors, and test runs.
