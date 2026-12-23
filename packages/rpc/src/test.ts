import type { CallOptions, Result } from "./index.js";
import { install } from "./session.js";
import type { serde_json, taba } from "#taba/index.js";

type Outcome = taba.rpc.wire.Outcome;
type Value = serde_json.value.Value;
type Handler = (request: Value, options?: CallOptions) => unknown;

/** Bindings by procedure name, like `{ "todos::Add": addTodo }`. */
export type Procedures = Record<string, (...args: any) => any>;

/** A test runner, such as Vitest. */
export interface Runner {
  /** The current test, the same object until it ends. */
  test(): object;

  /** Calls `fn` when the current test ends. */
  finally(fn: () => void): void;
}

export function mockingWith<P extends Procedures>(runner: Runner, procedures: P) {
  const names = new Map(Object.entries(procedures).map(([name, binding]) => [binding, name]));
  const tests = new WeakMap<object, Map<string, Handler>>();

  function currentHandlers() {
    const test = runner.test();
    let handlers = tests.get(test);
    if (!handlers) {
      handlers = new Map();
      tests.set(test, handlers);
      runner.finally(() => tests.delete(test));
    }

    return handlers;
  }

  /** Rust's rejection, failing the test with `error` unless {@link panic} threw it. */
  function rejected(kind: "Unknown" | "Panic", error: unknown): Outcome {
    if (!(error instanceof Panic)) {
      runner.finally(() => {
        throw error;
      });
    }

    const message = error instanceof Error ? error.message : String(error);
    return { kind: "Reject", value: { kind, value: message } };
  }

  install({
    async call(name, json, options) {
      const handle = currentHandlers().get(name);
      if (!handle) return rejected("Unknown", new Error(`no handler for \`${name}\``));
      const request = JSON.parse(json);

      try {
        return outcome((await handle(request, options)) as Result<unknown, unknown>);
      } catch (error) {
        if (options?.signal?.aborted) throw error;
        return rejected("Panic", error);
      }
    },

    async *asyncIterator(name, json, options) {
      const handle = currentHandlers().get(name);
      if (!handle) {
        yield rejected("Unknown", new Error(`no handler for \`${name}\``));
        return;
      }

      const request = JSON.parse(json);
      try {
        const replies = handle(request, options) as AsyncIterable<Result<unknown, unknown>>;
        for await (const reply of replies) {
          yield outcome(reply);
          if (!reply.ok) return;
        }
      } catch (error) {
        if (!options.signal.aborted) yield rejected("Panic", error);
      }
    },
  });

  return <T extends P[keyof P]>(binding: T, handler: NoInfer<T>) => {
    const handlers = currentHandlers();
    const name = names.get(binding);
    if (!name) throw new TypeError(`\`${binding.name}\` isn't a binding`);
    if (handlers.has(name)) throw new Error(`\`${name}\` is already mocked`);

    // null request ergonomics
    const takesRequest = binding.length === 2;
    handlers.set(name, takesRequest ? handler : (_, options) => handler(options));
  };
}

class Panic extends Error {}

/**
 * Rejects the call as if Rust's handler had panicked.
 *
 * The caller gets a `Rejection` with `kind: "Panic"` and `message`, and the test carries on. Any
 * other throw from a handler rejects the same way, but fails the test.
 *
 * ```ts
 * mock(addTodo, async () => panic("the database is locked"));
 * await expect(addTodo("buy milk")).rejects.toMatchObject({ kind: "Panic" });
 * ```
 */
export function panic(message: string): never {
  throw new Panic(message);
}

/**
 * A handler's reply for a procedure that worked, like Rust's `Ok(value)`.
 *
 * The caller's binding resolves to `{ ok: true, value }`.
 *
 * ```ts
 * mock(listTodos, async () => ok([{ title: "buy milk", done: false }]));
 * ```
 */
export function ok<T>(value: T): { ok: true; value: T } {
  return { ok: true, value };
}

/**
 * A handler's reply for a procedure that failed, like Rust's `Err(error)`.
 *
 * The caller's binding resolves to `{ ok: false, error }`.
 *
 * ```ts
 * mock(removeTodo, async () => err("no such todo"));
 * ```
 */
export function err<E>(error: E): { ok: false; error: E } {
  return { ok: false, error };
}

function outcome(reply: Result<unknown, unknown>): Outcome {
  return reply.ok
    ? { kind: "Value", value: json(reply.value) }
    : { kind: "Error", value: json(reply.error) };
}

/** `value` through JSON, as the wire carries it. */
function json(value: unknown): Value {
  return JSON.parse(JSON.stringify(value));
}
