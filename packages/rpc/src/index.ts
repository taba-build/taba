import { session, type Session } from "./session.js";
import type { taba } from "#taba/index.js";

/** What a procedure resolves to. A `never` error erases `ok: false`. */
export type Result<T, E> =
  | { ok: true; value: T }
  | ([E] extends [never] ? never : { ok: false; error: E });

/** Thrown when taba rejects a request. */
export interface Rejection extends Error {
  name: "Rejection";
  kind: taba.rpc.wire.Rejection["kind"];
}

export function isRejection(error: unknown): error is Rejection {
  return error instanceof Error && error.name === "Rejection";
}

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

/** Returns an async iterator over the procedure `name`. */
export const asyncIterator: Session["asyncIterator"] = (...args) =>
  session().asyncIterator(...args);
