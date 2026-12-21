/**
 * Each reply on stdin as taba's runtime parses it, and the JSON it writes back as a request.
 *
 * Run it through `cargo xtask generate`.
 */

import { text } from "node:stream/consumers";
import { inspect } from "node:util";

const replies: string[] = JSON.parse(await text(process.stdin));
const parsed = replies.map((reply) => {
  const value: unknown = JSON.parse(reply);
  return {
    inspect: inspect(value, { depth: Infinity, breakLength: Infinity, compact: Infinity }),
    json: JSON.stringify(value),
  };
});

process.stdout.write(JSON.stringify(parsed));
