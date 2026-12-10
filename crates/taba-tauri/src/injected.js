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
  const encoder = new TextEncoder();
  /** Starts a session over `transport`. */
  function createSession(transport) {
    const mailbox = [];
    const calls = /* @__PURE__ */ new Map();
    const iterators = /* @__PURE__ */ new Map();
    const connected = transport.connect();
    let flushing = false;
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
      mailbox.push(message);
      if (!flushing) {
        flushing = true;
        flush().catch(fail);
      }
    }
    async function flush() {
      const session = await connected;
      while (mailbox.length > 0) await session.send(encode(session.id, mailbox.splice(0)));
      flushing = false;
    }
    /** Skips and rejects any request `JSON.stringify` throws on. */
    function encode(id, batch) {
      try {
        return body([id, batch]);
      } catch {
        return body([
          id,
          batch.filter((message) => {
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
          }),
        ]);
      }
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
    const call = async (name, request, { signal } = {}) => {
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
      return result(
        await wait(calls, {
          kind: "Call",
          value: [id, name, request],
        }).finally(() => {
          signal?.removeEventListener("abort", cancel);
        }),
      );
    };
    const asyncIterator = async function* (name, request, { signal }) {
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
      let running = true;
      try {
        while (running) {
          signal.throwIfAborted();
          const answer = await wait(iterators, {
            kind: "Next",
            value: id,
          });
          running = answer?.kind === "Value";
          if (answer === null) return;
          yield result(answer);
        }
      } finally {
        signal.removeEventListener("abort", cancel);
        if (running && !signal.aborted) cancel();
      }
    };
    /** Hands each frame to its waiter until a poll rejects. */
    async function polls() {
      const session = await connected;
      const poll = body(session.id);
      for (;;) {
        const frame = await session.poll(poll);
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
    polls().catch(fail);
    return Object.freeze({
      call,
      asyncIterator,
    });
  }
  function body(value) {
    return encoder.encode(JSON.stringify(value));
  }
  function idOf(message) {
    return message.kind === "Call" || message.kind === "AsyncIter"
      ? message.value[0]
      : message.value;
  }
  function take(waiters, id) {
    const waiter = waiters.get(id);
    waiters.delete(id);
    return waiter;
  }
  function rejection({ kind, value }) {
    return Object.assign(new Error(value), {
      name: "Rejection",
      kind,
    });
  }
  /** Called after the request's `await`, so a rejection's stack shows the caller, not `polls`. */
  function result(answer) {
    switch (answer.kind) {
      case "Value":
        return {
          ok: true,
          value: answer.value,
        };
      case "Error":
        return {
          ok: false,
          error: answer.value,
        };
      case "Reject":
        throw rejection(answer.value);
    }
  }
  //#endregion
  //#region crates/taba-tauri/src/injected.ts
  /** taba-tauri's commands, over Tauri's `invoke`. */
  const tauri = {
    async connect() {
      return {
        id: await invoke("taba::connect"),
        send: (body) => invoke("taba::send", body),
        poll: (body) => invoke("taba::poll", body),
      };
    },
  };
  if (window.top === window)
    Object.defineProperty(globalThis, SESSION, { value: createSession(tauri) });
  //#endregion
})();
