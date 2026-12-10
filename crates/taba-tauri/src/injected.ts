import { invoke } from "@tauri-apps/api/core";

import { createSession, SESSION, type Transport } from "#rpc/session.js";

/** taba-tauri's commands, over Tauri's `invoke`. */
const tauri: Transport = {
  async connect() {
    return {
      id: await invoke("taba::connect"),
      send: (body) => invoke("taba::send", body),
      poll: (body) => invoke("taba::poll", body),
    };
  },
};

// main frame only, preventing iframes from affecting the page's session
if (window.top === window) {
  Object.defineProperty(globalThis, SESSION, { value: createSession(tauri) });
}
