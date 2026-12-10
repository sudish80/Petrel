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
  window cannot be uncovered for capture in this session. Needs an
  interactive/unfocused session, Xvfb, or a CI virtual display. Until
  then, UI verification is limited to window-lifecycle checks plus unit,
  integration, and static checks.
