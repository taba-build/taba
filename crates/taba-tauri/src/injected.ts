import { invoke } from "@tauri-apps/api/core";

import type { Result } from "#rpc/index.js";
import { SESSION, type Session } from "#rpc/session.js";
import type { serde_json, taba } from "#rpc/taba.js";

type Answer = taba.rpc.wire.Answer;
type Frame = taba.rpc.wire.Frame;
type Message = taba.rpc.wire.Message.Input;

/** An app's `Err`. */
class Failed {
  readonly error: serde_json.value.Value;

  constructor(error: serde_json.value.Value) {
    this.error = error;
  }
}

type Waiter<T> = {
  resolve: (answer: T) => void;
  reject: (reason: unknown) => void;
};

type Waiters<T> = Map<number, Waiter<T>>;

const encoder = new TextEncoder();
const outbox: Message[] = [];
const calls: Waiters<Answer> = new Map();
const iterators: Waiters<Answer | null> = new Map();
let session: taba.rpc.sessions.SessionId;
let locked = true; // nothing sends until connect answers
let nextId = 0;
let failed: { reason: unknown } | undefined;

/** Rejects every pending and later request with `reason`. */
function fail(reason: unknown) {
  failed ??= { reason };
  for (const waiters of [calls, iterators]) {
    for (const waiter of waiters.values()) waiter.reject(reason);
    waiters.clear();
  }
}

/** Batches `message` with whatever is queued when the next send starts. */
function queue(message: Message) {
  if (failed) return;
  outbox.push(message);
  if (!locked) {
    locked = true;
    queueMicrotask(() => flush().catch(fail));
  }
}

async function flush() {
  // one send at a time keeps the messages in order
  while (outbox.length > 0) await invoke("taba::send", encode(outbox.splice(0)));
  locked = false;
}

/** Skips and rejects any request `JSON.stringify` throws on. */
function encode(batch: Message[]): Uint8Array {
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
            break;
          case "Next":
          case "Cancel":
            break; // no request to throw on
        }
        return false;
      }
    });
    return body([session, good]);
  }
}

function body(value: taba.rpc.wire.Batch.Input | taba.rpc.sessions.SessionId.Input): Uint8Array {
  return encoder.encode(JSON.stringify(value));
}

function idOf(message: Message): number {
  return message.kind === "Call" || message.kind === "AsyncIter" ? message.value[0] : message.value;
}

function wait<T>(waiters: Waiters<T>, message: Message): Promise<T> {
  return new Promise((resolve, reject) => {
    if (failed) {
      reject(failed.reason);
      return;
    }
    waiters.set(idOf(message), { resolve, reject });
    queue(message);
  });
}

function take<T>(waiters: Waiters<T>, id: number): Waiter<T> | undefined {
  const waiter = waiters.get(id);
  waiters.delete(id);
  return waiter;
}

async function call<T>(
  name: string,
  request: serde_json.value.Value.Input,
  { signal }: { signal?: AbortSignal } = {},
): Promise<T> {
  signal?.throwIfAborted();

  const id = nextId++;
  const cancel = () => {
    take(calls, id)?.reject(signal?.reason);
    queue({ kind: "Cancel", value: id });
  };

  signal?.addEventListener("abort", cancel);
  const answer = await wait(calls, { kind: "Call", value: [id, name, request] }).finally(() => {
    signal?.removeEventListener("abort", cancel);
  });

  switch (answer.kind) {
    case "Value":
      return answer.value as T;
    case "Error":
      return new Failed(answer.value) as T;
    case "Reject":
      throw answer.value;
  }
}

async function* subscribe<T>(
  name: string,
  request: serde_json.value.Value.Input,
  signal: AbortSignal,
): AsyncGenerator<T, void, undefined> {
  signal.throwIfAborted();

  const id = nextId++;
  const cancel = () => {
    take(iterators, id)?.reject(signal.reason);
    queue({ kind: "Cancel", value: id });
  };

  signal.addEventListener("abort", cancel);
  queue({ kind: "AsyncIter", value: [id, name, request] });
  try {
    for (;;) {
      signal.throwIfAborted();

      const answer = await wait(iterators, { kind: "Next", value: id });
      if (answer === null) return;
      switch (answer.kind) {
        case "Value":
          yield answer.value as T;
          break;
        case "Error":
          yield new Failed(answer.value) as T;
          return; // an app's error is a stream's last item
        case "Reject":
          throw answer.value;
      }
    }
  } finally {
    signal.removeEventListener("abort", cancel);
    if (!signal.aborted) cancel(); // an abort already cancelled
  }
}

async function tryCall<T, E>(...args: Parameters<Session["tryCall"]>): Promise<Result<T, E>> {
  return outcome<T, E>(await call<serde_json.value.Value | Failed>(...args));
}

async function* trySubscribe<T, E>(
  ...args: Parameters<Session["trySubscribe"]>
): AsyncGenerator<Result<T, E>, void, undefined> {
  for await (const value of subscribe<serde_json.value.Value | Failed>(...args))
    yield outcome<T, E>(value);
}

/** The one place a `{ ok, ... }` is built. */
function outcome<T, E>(value: serde_json.value.Value | Failed): Result<T, E> {
  return value instanceof Failed
    ? { ok: false, error: value.error as E }
    : { ok: true, value: value as T };
}

/** Hands each frame to its waiter until a poll rejects. */
async function polls() {
  for (;;) {
    const frame = await invoke<Frame>("taba::poll", body(session));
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

// main frame only, preventing iframes from affecting the page's session
if (window.top === window) {
  const instance = Object.freeze({ call, subscribe, tryCall, trySubscribe }) satisfies Session;
  Object.defineProperty(globalThis, SESSION, { value: instance });
  invoke<taba.rpc.sessions.SessionId>("taba::connect")
    .then((id) => {
      session = id;
      flush().catch(fail);
      return polls();
    })
    .catch(fail);
}
