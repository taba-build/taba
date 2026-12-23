import type { AsyncIteratorOptions, CallOptions, Rejection, Result, Transport } from "./index.js";
import type { serde_json, taba } from "#taba/index.js";
import { overTransport } from "./wire.js";

type Outcome = taba.rpc.wire.Outcome;
type Value = serde_json.value.Value;

/** TypeScript's half of a taba session. */
export type Session = {
  call: (name: string, json: string, options?: CallOptions) => Promise<Outcome>;

  asyncIterator: (
    name: string,
    json: string,
    options: AsyncIteratorOptions,
  ) => AsyncGenerator<Outcome, void, undefined>;
};

let current: Session | undefined;

/** Starts the session every procedure calls through, over `transport`. */
export default function connect(transport: Transport) {
  current = overTransport(transport);
}

/** Make session the current session. */
export function install(session: Session) {
  current = session;
}

function session(): Session {
  if (!current) throw new Error("taba isn't connected");
  return current;
}

/** Calls the procedure `name`. */
export async function call<T, E = never>(
  name: string,
  request: Value,
  options?: CallOptions,
): Promise<Result<T, E>> {
  return result(
    await until(options?.signal, () =>
      session().call(name, JSON.stringify(request ?? null), options),
    ),
  );
}

/** Iterates the procedure `name`'s replies. */
export async function* asyncIterator<T, E = never>(
  name: string,
  request: Value,
  options: AsyncIteratorOptions,
): AsyncGenerator<Result<T, E>, void, undefined> {
  const outcomes = session().asyncIterator(name, JSON.stringify(request ?? null), options);
  try {
    for (;;) {
      const next = await until(options.signal, () => outcomes.next());
      if (next.done) return;
      yield result(next.value);
    }
  } finally {
    void outcomes.return();
  }
}

/**
 * Settles as `fn()` does, or rejects with `signal.reason` if `signal` aborts first.
 *
 * An already aborted `signal` rejects without calling `fn`.
 */
function until<T>(signal: AbortSignal | undefined, fn: () => Promise<T>): Promise<T> {
  const settled = new AbortController();
  return new Promise<T>((resolve, reject) => {
    signal?.throwIfAborted();
    signal?.addEventListener("abort", () => reject(signal.reason), { signal: settled.signal });
    fn().then(resolve, reject);
  }).finally(() => settled.abort());
}

function result<T, E>({ kind, value }: Outcome): Result<T, E> {
  switch (kind) {
    case "Value":
      return { ok: true, value } as Result<T, E>;
    case "Error":
      return { ok: false, error: value } as Result<T, E>;
    case "Reject": {
      throw Object.assign(new Error(value.value), {
        name: "Rejection" as const,
        kind: value.kind,
      }) satisfies Rejection;
    }
  }
}
