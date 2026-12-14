---
name: browser-qa
description: Verify live web apps and localhost endpoints using Tervixa Wiggle's wired Browser pane (`wiggle_browser_open`, `wiggle_browser_inspect`, `wiggle_browser_actuate`) with WebView2 DOM accessibility trees, readable text, HTTP status, and captured console errors.
---

# Browser QA

Tervixa Wiggle's built-in `wiggle` MCP server gives you live control of the embedded WebView2 Browser pane plus HTTP/HTML fallback inspection:

1. Call `wiggle_browser_open` with the `http://` or `https://` URL (e.g. `http://localhost:3000`) to open it live side-by-side and inspect HTTP status, page title, `[ref=eN]` interactive elements, visible text, and runtime console errors.
2. Call `wiggle_browser_actuate` (`click`, `type`, `scroll`) with `[ref=eN]` or CSS selectors, then verify the updated DOM snapshot and `consoleErrors`.
3. For backend/source defects uncovered during QA, read and patch the source files and run the project's test suite.
4. Report only observed URLs, statuses, DOM refs, console errors, and test runs.
