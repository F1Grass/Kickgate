// Talks to the Rust side via Tauri commands defined in src-tauri/src/main.rs.
const { invoke } = window.__TAURI__.core;

async function showInfo() {
  const info = await invoke("app_info");
  document.getElementById("info").textContent =
    `v${info.version} · ${info.blocked_artists} AI artists blocked`;
}

async function showDemoMix() {
  const mix = await invoke("demo_mix");
  const list = document.getElementById("order");
  list.innerHTML = "";
  mix.order.forEach((name, i) => {
    const li = document.createElement("li");
    li.textContent = name;
    const t = mix.transitions[i];
    if (t) {
      const small = document.createElement("small");
      small.textContent = `→ blend ${t.crossfade_secs.toFixed(1)}s, tempo ×${t.tempo_ratio.toFixed(3)}`;
      li.appendChild(small);
    }
    list.appendChild(li);
  });
}

document.getElementById("mix").addEventListener("click", showDemoMix);
showInfo();
