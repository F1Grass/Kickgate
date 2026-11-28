// Saved data (settings, last song, history...). In the app it lives in Rust
// (src-tauri/src/storage.rs, files in the app's data folder): everything saved is
// handed to the page before it starts, so reading is instant, and saving goes
// to Rust. In a plain browser (UI tests) it falls back to localStorage.
const Store = (() => {
  const boot = window.__KICKGATE_STORE__;
  const core = window.__TAURI__ && window.__TAURI__.core;
  const native = !!(boot && core);
  const mem = native ? { ...boot } : {};
  const ls = (fn) => { try { return fn(); } catch (_) { return null; } };
  function get(key) {
    if (!native) return ls(() => localStorage.getItem(key));
    if (key in mem) return mem[key];
    // first start with Rust storage: bring over what the web view had saved
    const old = ls(() => localStorage.getItem(key));
    if (old != null) set(key, old);
    return old;
  }
  function set(key, value) {
    if (!native) { ls(() => localStorage.setItem(key, value)); return; }
    if (mem[key] === value) return;
    mem[key] = value;
    core.invoke("store_set", { key, value }).catch((e) => console.warn("[Kickgate] could not save", key, e));
  }
  return { get, set, native };
})();
