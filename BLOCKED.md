# Blocked

Items moved here after three failed attempts or because they require an
unavailable environment.

## Currently blocked

- **Graphical UI screenshot/video verification** — requires a running native
  display and WebView environment. The autonomous loop will use unit,
  integration, and static checks until a display is available.
- **TypeScript compiler verification** — `tsc` is not installed in the current
  environment and package installation is avoided. JS/TS changes are checked
  statically and must be compiled in CI or an environment with TypeScript.
