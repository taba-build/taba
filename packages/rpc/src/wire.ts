import type { Transport } from "./index.js";
import type { Session } from "./session.js";
import type { taba } from "#taba/index.js";

type Outcome = taba.rpc.wire.Outcome;
type Message<T> = taba.rpc.wire.Message.Input<T>;
type Step = taba.rpc.wire.Step;

type Start = { procedure: string; json: string };

type Waiter<T> = {
  resolve: (outcome: T) => void;
  reject: (reason: unknown) => void;
};

type Waiters<T> = Map<number, Waiter<T>>;

const encoder = new TextEncoder();

export function overTransport(transport: Transport): Session {
  const mailbox: Message<Start>[] = [];
  const calls: Waiters<Outcome> = new Map();
  const iterators: Waiters<Step> = new Map();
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
  function queue(message: Message<Start>) {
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
    while (mailbox.length > 0) await session.send(encode(mailbox.splice(0)));
    flushing = false;
  }

  function wait<T>(waiters: Waiters<T>, id: number): Promise<T> {
    return new Promise((resolve, reject) => {
      if (failed) {
        reject(failed.reason);
        return;
      }

      waiters.set(id, { resolve, reject });
    });
  }

  /** Hands each answer to its waiter until a poll rejects. */
  async function polls() {
    const session = await connected;

    for (;;) {
      const { id, reply } = await session.poll();
      switch (reply.kind) {
        case "Call":
          take(calls, id)?.resolve(reply.value);
          break;
        case "AsyncIter":
          take(iterators, id)?.resolve(reply.value);
          break;
      }
    }
  }

  polls().catch(fail);

  return {
    call(name, json, { signal } = {}) {
      const id = nextId++;
      const cancel = () => {
        take(calls, id)?.reject(signal?.reason);
        queue({ id, ask: { kind: "Cancel" } });
      };

      signal?.addEventListener("abort", cancel);
      queue({ id, ask: { kind: "Call", value: { procedure: name, json } } });
      return wait(calls, id).finally(() => {
        signal?.removeEventListener("abort", cancel);
      });
    },

    async *asyncIterator(name, json, { signal }) {
      const id = nextId++;
      const cancel = () => {
        take(iterators, id)?.reject(signal.reason);
        queue({ id, ask: { kind: "Cancel" } });
      };

      signal.addEventListener("abort", cancel);
      queue({ id, ask: { kind: "AsyncIter", value: { procedure: name, json } } });

      let running = true;
      try {
        while (running) {
          queue({ id, ask: { kind: "Next" } });
          const step = await wait(iterators, id);
          switch (step.kind) {
            case "Next":
              yield { kind: "Ok", value: step.value };
              break;
            case "End":
              running = false;
              if (step.value) yield step.value;
              break;
          }
        }
      } finally {
        signal.removeEventListener("abort", cancel);
        if (running && !signal.aborted) cancel(); // an abort already canceled
      }
    },
  };
}

function encode(messages: Message<Start>[]): Uint8Array<ArrayBuffer> {
  return encoder.encode(messages.flatMap(lines).join("\n"));
}

function lines({ id, ask }: Message<Start>): string[] {
  switch (ask.kind) {
    case "Call":
    case "AsyncIter": {
      const { procedure, json } = ask.value;
      const line: Message<string> = { id, ask: { kind: ask.kind, value: procedure } };
      return [JSON.stringify(line), json];
    }
    case "Next":
    case "Cancel":
      return [JSON.stringify({ id, ask })];
  }
}

function take<T>(waiters: Waiters<T>, id: number): Waiter<T> | undefined {
  const waiter = waiters.get(id);
  waiters.delete(id);
  return waiter;
}
