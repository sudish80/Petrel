//! The frontend bridge bootstrap script.
//!
//! Injected into every WebView before page scripts. Exposes a minimal
//! `window.__petrel__` object with `invoke` and a resolver used by the
//! runtime to deliver command responses.

pub const BRIDGE_SCRIPT: &str = r#"
(function () {
  'use strict';
  var pending = {};
  var seq = 0;
  function resolve(json) {
    var msg;
    if (typeof json === 'string') {
      try { msg = JSON.parse(json); } catch (e) { return; }
    } else {
      msg = json;
    }
    var p = pending[msg.id];
    if (!p) return;
    delete pending[msg.id];
    if (msg.kind === 'Ok') p.resolve(msg.value); else p.reject(new Error(msg.error));
  }
  window.__petrel__ = {
    invoke: function (command, payload) {
      return new Promise(function (resolve, reject) {
        var id = ++seq;
        pending[id] = { resolve: resolve, reject: reject };
        var msg = { id: id, command: command, payload: payload || {} };
        window.ipc.postMessage(JSON.stringify(msg));
      });
    },
    listen: function (name, cb) {
      window.addEventListener('petrel:' + name, function (e) { cb(e.detail); });
    }
  };
  window.__petrel_resolve__ = resolve;
})();
"#;

#[cfg(test)]
mod tests {
    use super::BRIDGE_SCRIPT;

    #[test]
    fn resolver_accepts_string_or_object_payloads() {
        // The runtime delivers responses as a JSON string literal, but the
        // resolver must not hang invoke() if it ever receives an object.
        assert!(BRIDGE_SCRIPT.contains("typeof json === 'string'"));
        assert!(BRIDGE_SCRIPT.contains("JSON.parse(json)"));
        assert!(BRIDGE_SCRIPT.contains("msg.kind === 'Ok'"));
    }
}
