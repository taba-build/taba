import { invoke } from "@tauri-apps/api/core";

import type { Transport } from "./index.js";

/** taba-tauri's commands, over Tauri's `invoke`. */
export const tauri: Transport = {
  async connect() {
    return {
      id: await invoke("taba::connect"),
      send: (body) => invoke("taba::send", body),
      poll: (body) => invoke("taba::poll", body),
    };
  },
};
