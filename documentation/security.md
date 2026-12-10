# Security model

Petrel follows capability-based security and the principle of least
privilege.

- Commands compiled into the application are trusted by construction.
- Plugin commands are registered only when the application explicitly grants
  a capability matching the command name (for example `fs:read_text_file`).
- Capabilities declare permissions and typed scopes (`fs`, `exec`).
- Filesystem scopes normalize paths (canonicalizing where possible) and
  reject `..` escapes both in the capability layer and in the filesystem
  plugin's own base-directory confinement.
- Process execution is policy-gated twice: the capability check, plus the
  process plugin's own program allowlist (`allowed_programs` in plugin
  config), which denies every program by default.
- Clipboard, dialog, and notification plugins shell out to platform tools
  (`wl-copy`/`xclip`, `zenity`, `notify-send`, `pbcopy`, `osascript`, …).
  Payload text is passed as argv or environment variables — never through
  a shell — and escaped where a tool takes a script string.
- The shortcut plugin is an application-local accelerator registry; it
  does not and cannot claim OS-global hotkey registration.
- Platform windows/WebViews are main-thread affine. The runtime records
  its building thread and refuses window/event-loop entry from other
  threads, and WebView handle methods return a typed error off-thread,
  instead of invoking platform code unsafely from background threads.
- WebView configuration does not enable devtools unless a debug build opts
  in. A Content Security Policy can be added by the application's HTML.
- Updates require signature verification; unsigned artifacts must never be
  installed.

Threat model notes: frontend code is untrusted input. Every IPC payload must
be validated by its handler; never trust a command name alone for sensitive
operations. Plugin isolation via WebAssembly is planned; the current
registry, manifest and permission gates are the foundation for it.
