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
- Process execution is policy-gated; child processes must be approved.
- WebView configuration does not enable devtools unless a debug build opts
  in. A Content Security Policy can be added by the application's HTML.
- Updates require signature verification; unsigned artifacts must never be
  installed.

Threat model notes: frontend code is untrusted input. Every IPC payload must
be validated by its handler; never trust a command name alone for sensitive
operations. Plugin isolation via WebAssembly is planned; the current
registry, manifest and permission gates are the foundation for it.
