import { invoke } from "@tauri-apps/api/core";

import type { Transport } from "./index.js";

/** taba-tauri's commands, over Tauri's `invoke`. */
export const tauri: Transport = {
  async connect() {
    const headers = { "Taba-Session": await invoke<string>("taba::connect") };
    return {
      send: (body) => invoke("taba::send", body, { headers }),
      poll: () => invoke("taba::poll", {}, { headers }),
    };
  },
};
