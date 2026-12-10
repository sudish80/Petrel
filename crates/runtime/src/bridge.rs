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
    try { msg = JSON.parse(json); } catch (e) { return; }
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
