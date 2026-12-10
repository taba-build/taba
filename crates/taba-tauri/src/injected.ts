import { invoke } from "@tauri-apps/api/core";

import type { AsyncIteratorOptions, CallOptions, Rejection, Result } from "#rpc/index.js";
import { SESSION, type Session } from "#rpc/session.js";
import type { serde_json, taba } from "#rpc/taba/index.js";

type Answer = taba.rpc.wire.Answer;
type Frame = taba.rpc.wire.Frame;
type Message = taba.rpc.wire.Message.Input;

type Waiter<T> = {
  resolve: (answer: T) => void;
  reject: (reason: unknown) => void;
};

type Waiters<T> = Map<number, Waiter<T>>;

const encoder = new TextEncoder();
const mailbox: Message[] = [];
const calls: Waiters<Answer> = new Map();
const iterators: Waiters<Answer | null> = new Map();
let session: taba.rpc.sessions.SessionId;
let flushing = true; // connect's answer starts the first flush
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
  mailbox.push(message);
  if (!flushing) {
    flushing = true;
    queueMicrotask(() => flush().catch(fail));
  }
}

async function flush() {
  // one send at a time keeps the messages in order
  while (mailbox.length > 0) await invoke("taba::send", encode(mailbox.splice(0)));
  flushing = false;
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

function rejection({ kind, value }: taba.rpc.wire.Rejection): Rejection {
  return Object.assign(new Error(value), { name: "Rejection" as const, kind });
}

/** Called after the request's `await`, so a rejection's stack shows the caller, not `polls`. */
function result<T, E>(answer: Answer): Result<T, E> {
  switch (answer.kind) {
    case "Value":
      return { ok: true, value: answer.value } as Result<T, E>;
    case "Error":
      return { ok: false, error: answer.value } as Result<T, E>;
    case "Reject":
      throw rejection(answer.value);
  }
}

async function call<T, E>(
  name: string,
  request: serde_json.value.Value.Input,
  { signal }: CallOptions = {},
): Promise<Result<T, E>> {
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

  return result(answer);
}

async function* asyncIterator<T, E>(
  name: string,
  request: serde_json.value.Value.Input,
  { signal }: AsyncIteratorOptions,
): AsyncGenerator<Result<T, E>, void, undefined> {
  signal.throwIfAborted();

  const id = nextId++;
  const cancel = () => {
    take(iterators, id)?.reject(signal.reason);
    queue({ kind: "Cancel", value: id });
  };

  signal.addEventListener("abort", cancel);
  queue({ kind: "AsyncIter", value: [id, name, request] });

  let running = true;
  try {
    while (running) {
      signal.throwIfAborted();

      const answer = await wait(iterators, { kind: "Next", value: id });
      running = answer?.kind === "Value"; // any other answer is the last
      if (answer === null) return;
      yield result(answer);
    }
  } finally {
    signal.removeEventListener("abort", cancel);
    if (running && !signal.aborted) cancel(); // an abort already cancelled
  }
}

/** Hands each frame to its waiter until a poll rejects. */
async function polls() {
  const poll = body(session);
  for (;;) {
    const frame = await invoke<Frame>("taba::poll", poll);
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
  const instance = Object.freeze({ call, asyncIterator }) satisfies Session;
  Object.defineProperty(globalThis, SESSION, { value: instance });
  invoke<taba.rpc.sessions.SessionId>("taba::connect")
    .then((id) => {
      session = id;
      flush().catch(fail);
      return polls();
    })
    .catch(fail);
}
