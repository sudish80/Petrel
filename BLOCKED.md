# Blocked

Items moved here after three failed attempts or because they require an
unavailable environment.

## Currently blocked

- **Graphical UI screenshot verification** — narrowed 2026-12-10: a display
  *is* available (`DISPLAY=:0`, Xorg) and the hello example launches
  verified (native window created, `IsViewable`, 720×480, correct title,
  runs until externally stopped, empty stderr). Pixel/screenshot
  verification is still blocked: the focused fullscreen terminal covers
  the app window, and Mutter ignores external `XRaiseWindow`/`XMoveWindow`
  moves, EWMH `_NET_ACTIVE_WINDOW`/`_NET_WM_DESKTOP` messages, and XTest
  Super+H hide-window synthetic keys from other X clients, so the app
  window cannot be uncovered for capture in this session.

  Update 2026-12-10: a `gui-smoke` CI job now performs exactly this
  verification on a virtual Xvfb display (window-tree assertion +
  screenshot artifact). It has not run yet — this repository has no
  remote configured — so local pixel verification remains outstanding
  until the first CI run or an interactive/unfocused session. Window
  *behavior* verification does work locally: frontend `window:create`
  was verified end-to-end via X11 window listing (second window created
  from page JS).

  Update 2026-12-10 (later): screenshots were captured. Two techniques
  worked to *see* the window — `wmctrl` moving it to workspace 2 and
  switching there (Mutter honors wmctrl's timestamped messages), and
  Xvfb (now installed locally, with Openbox). However, in this VM the
  WebKitGTK page content paints blank (dark background, no DOM pixels)
  on *both* the real X11 display and Xvfb, under every combination
  tried (`WEBKIT_DISABLE_DMABUF_RENDERER`, compositing-mode disable,
  sandbox-disable env, software GL). A minimal upstream `wry`+`tao`
  program with a red background reproduces the same blank window, so
  this is an environment compositing limitation, not a Petrel bug:
  page JS demonstrably runs (IPC probe hits, `window:create` creates
  windows), only presentation fails here. Screenshots are saved as
  `petrel-screenshot.png` (gitignored). Proper content verification
  still needs the CI run or a non-VM display.
