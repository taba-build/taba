import type { Transport } from "./index.js";
import type { Session } from "./session.js";
import type { taba } from "#taba/index.js";

type Answer = taba.rpc.wire.Answer;
type Message = taba.rpc.wire.Message.Input;

type Waiter<T> = {
  resolve: (answer: T) => void;
  reject: (reason: unknown) => void;
};

type Waiters<T> = Map<number, Waiter<T>>;

const encoder = new TextEncoder();

export function overTransport(transport: Transport): Session {
  const mailbox: Message[] = [];
  const calls: Waiters<Answer> = new Map();
  const iterators: Waiters<Answer | null> = new Map();
  const connected = transport.connect();
  let flushing = false;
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
      flush().catch(fail);
    }
  }

  async function flush() {
    const session = await connected;
    // one send at a time keeps the messages in order
    while (mailbox.length > 0) await session.send(encode(session.id, mailbox.splice(0)));
    flushing = false;
  }

  /** Skips and rejects any request `JSON.stringify` throws on. */
  function encode(id: taba.rpc.sessions.SessionId, batch: Message[]): Uint8Array<ArrayBuffer> {
    try {
      return body([id, batch]);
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
      return body([id, good]);
    }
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

  return {
    call(name, request, { signal } = {}) {
      const id = nextId++;
      const cancel = () => {
        take(calls, id)?.reject(signal?.reason);
        queue({ kind: "Cancel", value: id });
      };

      signal?.addEventListener("abort", cancel);
      return wait(calls, { kind: "Call", value: [id, name, request] }).finally(() => {
        signal?.removeEventListener("abort", cancel);
      });
    },

    async *asyncIterator(name, request, { signal }) {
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
          const answer = await wait(iterators, { kind: "Next", value: id });
          running = answer?.kind === "Value"; // any other answer is the last
          if (answer === null) return;
          yield answer;
        }
      } finally {
        signal.removeEventListener("abort", cancel);
        if (running && !signal.aborted) cancel(); // an abort already cancelled
      }
    },
  };
}

function body(
  value: taba.rpc.wire.Batch.Input | taba.rpc.sessions.SessionId.Input,
): Uint8Array<ArrayBuffer> {
  return encoder.encode(JSON.stringify(value));
}

function idOf(message: Message): number {
  return message.kind === "Call" || message.kind === "AsyncIter" ? message.value[0] : message.value;
}

function take<T>(waiters: Waiters<T>, id: number): Waiter<T> | undefined {
  const waiter = waiters.get(id);
  waiters.delete(id);
  return waiter;
}
