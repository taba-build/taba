(function () {
  "use strict";
  /**
   * Sends a message to the backend.
   * @example
   * ```typescript
   * import { invoke } from '@tauri-apps/api/core';
   * await invoke('login', { user: 'tauri', password: 'poiwe3h4r5ip3yrhtew9ty' });
   * ```
   *
   * @param cmd The command name.
   * @param args The optional arguments to pass to the command.
   * @param options The request options.
   * @return A promise resolving or rejecting to the backend response.
   *
   * @since 1.0.0
   */
  async function invoke(cmd, args = {}, options) {
    return window.__TAURI_INTERNALS__.invoke(cmd, args, options);
  }
  //#endregion
  //#region packages/rpc/src/session.ts
  /** The `globalThis` key a backend sets the {@link Session} on. */
  const SESSION = "__taba_session__";
  //#endregion
  //#region crates/taba-tauri/src/injected.ts
  /** An app's `Err`. */
  var Failed = class {
    constructor(error) {
      this.error = error;
    }
  };
  const encoder = new TextEncoder();
  const outbox = [];
  const calls = /* @__PURE__ */ new Map();
  const iterators = /* @__PURE__ */ new Map();
  let session;
  let locked = true;
  let nextId = 0;
  let failed;
  /** Rejects every pending and later request with `reason`. */
  function fail(reason) {
    failed ??= { reason };
    for (const waiters of [calls, iterators]) {
      for (const waiter of waiters.values()) waiter.reject(reason);
      waiters.clear();
    }
  }
  /** Batches `message` with whatever is queued when the next send starts. */
  function queue(message) {
    if (failed) return;
    outbox.push(message);
    if (!locked) {
      locked = true;
      queueMicrotask(() => flush().catch(fail));
    }
  }
  async function flush() {
    while (outbox.length > 0) await invoke("taba::send", encode(outbox.splice(0)));
    locked = false;
  }
  /** Skips and rejects any request `JSON.stringify` throws on. */
  function encode(batch) {
    try {
      return body([session, batch]);
    } catch {
      const good = batch.filter((message) => {
        try {
          JSON.stringify(message);
          return true;
        } catch (reason) {
          switch (message.kind) {
            case "Call":
              take(calls, message.value[0])?.reject(reason);
              break;
            case "AsyncIter":
              take(iterators, message.value[0])?.reject(reason);
          }
          return false;
        }
      });
      return body([session, good]);
    }
  }
  function body(value) {
    return encoder.encode(JSON.stringify(value));
  }
  function idOf(message) {
    return message.kind === "Call" || message.kind === "AsyncIter"
      ? message.value[0]
      : message.value;
  }
  function wait(waiters, message) {
    return new Promise((resolve, reject) => {
      if (failed) {
        reject(failed.reason);
        return;
      }
      waiters.set(idOf(message), {
        resolve,
        reject,
      });
      queue(message);
    });
  }
  function take(waiters, id) {
    const waiter = waiters.get(id);
    waiters.delete(id);
    return waiter;
  }
  async function call(name, request, { signal } = {}) {
    signal?.throwIfAborted();
    const id = nextId++;
    const cancel = () => {
      take(calls, id)?.reject(signal?.reason);
      queue({
        kind: "Cancel",
        value: id,
      });
    };
    signal?.addEventListener("abort", cancel);
    const answer = await wait(calls, {
      kind: "Call",
      value: [id, name, request],
    }).finally(() => {
      signal?.removeEventListener("abort", cancel);
    });
    switch (answer.kind) {
      case "Value":
        return answer.value;
      case "Error":
        return new Failed(answer.value);
      case "Reject":
        throw answer.value;
    }
  }
  async function* subscribe(name, request, signal) {
    signal.throwIfAborted();
    const id = nextId++;
    const cancel = () => {
      take(iterators, id)?.reject(signal.reason);
      queue({
        kind: "Cancel",
        value: id,
      });
    };
    signal.addEventListener("abort", cancel);
    queue({
      kind: "AsyncIter",
      value: [id, name, request],
    });
    try {
      for (;;) {
        signal.throwIfAborted();
        const answer = await wait(iterators, {
          kind: "Next",
          value: id,
        });
        if (answer === null) return;
        switch (answer.kind) {
          case "Value":
            yield answer.value;
            break;
          case "Error":
            yield new Failed(answer.value);
            return;
          case "Reject":
            throw answer.value;
        }
      }
    } finally {
      signal.removeEventListener("abort", cancel);
      if (!signal.aborted) cancel();
    }
  }
  async function tryCall(...args) {
    return outcome(await call(...args));
  }
  async function* trySubscribe(...args) {
    for await (const value of subscribe(...args)) yield outcome(value);
  }
  /** The one place a `{ ok, ... }` is built. */
  function outcome(value) {
    return value instanceof Failed
      ? {
          ok: false,
          error: value.error,
        }
      : {
          ok: true,
          value,
        };
  }
  /** Hands each frame to its waiter until a poll rejects. */
  async function polls() {
    for (;;) {
      const frame = await invoke("taba::poll", body(session));
      switch (frame.kind) {
        case "Call": {
          const [id, answer] = frame.value;
          take(calls, id)?.resolve(answer);
          break;
        }
        case "Next": {
          const [id, answer] = frame.value;
          take(iterators, id)?.resolve(answer);
          break;
        }
      }
    }
  }
  if (window.top === window) {
    const instance = Object.freeze({
      call,
      subscribe,
      tryCall,
      trySubscribe,
    });
    Object.defineProperty(globalThis, SESSION, { value: instance });
    invoke("taba::connect")
      .then((id) => {
        session = id;
        flush().catch(fail);
        return polls();
      })
      .catch(fail);
  }
  //#endregion
})();
