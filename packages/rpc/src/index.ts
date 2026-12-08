import { session, type Session } from "./session.js";
import type { taba } from "./taba.js";

/** What a procedure resolves to. A `never` error erases `ok: false`. */
export type Result<T, E> =
  | { ok: true; value: T }
  | ([E] extends [never] ? never : { ok: false; error: E });

export type Rejection = taba.rpc.wire.Rejection;

export interface CallOptions {
  /** Cancels the call. */
  signal?: AbortSignal;
}

export interface AsyncIteratorOptions {
  /** Ends the iterator, even while a `for await` is stuck waiting on Rust. */
  signal: AbortSignal;
}

/** Calls the procedure `name`. */
export const call: Session["call"] = (...args) => session().call(...args);

/** Subscribes to the procedure `name`, until `signal` aborts or its stream ends. */
export const subscribe: Session["subscribe"] = (...args) => session().subscribe(...args);
