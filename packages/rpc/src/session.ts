import type { AsyncIteratorOptions, CallOptions, Result } from "./index.js";
import type { serde_json } from "#taba/index.js";

/** The `globalThis` key a backend sets the {@link Session} on. */
export const SESSION = "__taba_session__";

/** TypeScript's half of a taba session. */
export type Session = {
  call: <T, E = never>(
    name: string,
    request: serde_json.value.Value.Input,
    options?: CallOptions,
  ) => Promise<Result<T, E>>;

  asyncIterator: <T, E = never>(
    name: string,
    request: serde_json.value.Value.Input,
    options: AsyncIteratorOptions,
  ) => AsyncGenerator<Result<T, E>, void, undefined>;
};

/**
 * The {@link Session}, throwing if there's none.
 *
 * Read on every call, so importing doesn't need one.
 */
export function session(): Session {
  const instance = (globalThis as { [SESSION]?: Session })[SESSION];
  if (!instance) throw new Error("taba can't find its session");
  return instance;
}
