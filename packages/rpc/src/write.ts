/**
 * Writes requests as JSON for Serde.
 *
 * `JSON.stringify` does most of the writing, because JS engines heavily optimize it. We only write
 * the values Serde writes differently, like `-0`. An override returns the raw JSON for those.
 */

/** JSON that goes into the request as-is. */
type RawJson =
  | `${number | bigint}`
  | `"${string}"`
  | `[${string}]`
  | `{${string}}`
  | "true"
  | "false"
  | "null";

/**
 * Returns a value's raw JSON, or the overrides for its children.
 *
 * Returns `undefined` to leave the value to `JSON.stringify`.
 */
export type Override = (value: any) => RawJson | Children | undefined;

/** The overrides for an object's keys or an array's items. */
type Children = {
  get: (key: string | number) => Override | undefined;

  /** Whether the Rust type declares the key, unlike a `HashMap`. */
  has?: (key: string | number) => boolean;
};

/** A JavaScript `bigint`, for Rust integers that can go past 2^53, like `u64`. */
export const bigint: Override = (value) => (typeof value === "bigint" ? `${value}` : undefined);

/**
 * A JavaScript `number`, which can be a float or an integer.
 *
 * Integers are only exact within 2^53, like Rust's `u32`.
 */
export const number: Override = (value) => {
  if (Object.is(value, -0)) return "-0.0";

  // past 2^53 an integer might be rounded, so Serde shouldn't read it as an exact one
  if (Number.isInteger(value) && !Number.isSafeInteger(value)) {
    return value.toExponential() as RawJson;
  }

  return undefined;
};

/** A JavaScript array, for Rust types like `Vec`. */
export function array(override: Override): Override {
  const children = { get: () => override };
  return (value) => (Array.isArray(value) ? children : undefined);
}

/** A JavaScript array with a fixed length, for Rust types like tuples. */
export function tuple(...overrides: readonly (Override | undefined)[]): Override {
  const children: Children = { get: (index) => overrides[index as number] };
  return (value) => (Array.isArray(value) ? children : undefined);
}

/** A JavaScript object with any string keys, for Rust types like `HashMap`. */
export function record(override: Override): Override {
  const children = { get: () => override };
  return (value) => (isObject(value) ? children : undefined);
}

/**
 * A JavaScript object with fixed keys, for Rust types like structs.
 *
 * `flattened` has the overrides for its `#[serde(flatten)]` fields.
 */
export function object(
  properties: readonly (readonly [key: string, override?: Override])[],
  ...flattened: readonly Override[]
): Override {
  const overrides = new Map<string | number, Override | undefined>(
    properties.map(([key, override]) => [key, override]),
  );
  const children: Children = {
    get: (key) => overrides.get(key),
    has: (key) => overrides.has(key),
  };

  const declared: Override = (value) => (isObject(value) ? children : undefined);

  // a flattened field's keys are in the same JSON object
  return flattened.reduce(both, declared);
}

/**
 * Any one of these, for Rust types like untagged enums.
 *
 * Only Serde knows which, so a key gets the overrides from all of them.
 */
export function union(head: Override, ...tail: readonly Override[]): Override {
  return tail.reduce(both, head);
}

function both(a: Override, b: Override): Override {
  return (value) => {
    const left = a(value);
    const right = b(value);

    // only objects and arrays can need both
    if (typeof left !== "object" || typeof right !== "object") return left ?? right;

    return {
      get(key) {
        const leftData = left.get(key);
        const rightData = right.get(key);

        // a `HashMap` doesn't get a key the other type declares
        if (left.has?.(key) && !right.has?.(key)) return leftData;
        if (right.has?.(key) && !left.has?.(key)) return rightData;

        // two enum variants can share a key, so try both overrides
        if (leftData && rightData) return both(leftData, rightData);
        return leftData ?? rightData;
      },
      has: (key) => Boolean(left.has?.(key) || right.has?.(key)),
    };
  };
}

/**
 * One of these, for Rust enums with `#[serde(tag = "...")]`.
 *
 * The tag says which, so a key only gets that variant's override.
 */
export function tagged(
  tag: string,
  variants: readonly (readonly [name: string, override: Override])[],
): Override {
  const overrides = new Map(variants);
  return (value) => overrides.get(value?.[tag])?.(value);
}

/** For Rust types that contain themselves, like `struct Todo { subtasks: Vec<Todo> }`. */
export function lazy(override: () => Override): Override {
  let built: Override | undefined;

  // runs for every value, so only build the override once
  return (value) => (built ??= override())(value);
}

/** Writes `request`, through its type's `override` if it has one. */
export function write(request: unknown, override?: Override): string {
  return (child(request, override) ?? stringify(request)) || "null";
}

/** `key` is what `JSON.stringify` passes to `toJSON`, which is `""` for the request itself. */
function child(
  value: any,
  override: Override | undefined,
  key: string | number = "",
): RawJson | "" | undefined {
  if (!override) return undefined;

  const json = callToJSON(key, value);

  // passing `value` would call its `toJSON` again
  return overridden(json, override) ?? (json === value ? undefined : stringify(json));
}

/** The result never has a `toJSON` of its own, or `JSON.stringify` would call that one too. */
function callToJSON(key: string | number, value: any): any {
  if (typeof value !== "object" || typeof value?.toJSON !== "function") return value;

  const json = value.toJSON(String(key));
  if (typeof json?.toJSON !== "function") return json;

  // copy it without its `toJSON`
  return Array.isArray(json) ? [...json] : { ...json, toJSON: undefined };
}

function overridden(value: any, override: Override): RawJson | undefined {
  const result = override(value);
  if (typeof result !== "object") return result;

  if (ancestors.includes(value)) throw new TypeError("cyclic structure");
  ancestors.push(value);

  try {
    return Array.isArray(value) ? items(value, result) : properties(value, result);
  } finally {
    // done with this value, even if a `toJSON` in it threw
    ancestors.pop();
  }
}

/** The objects and arrays being written, outermost first. */
const ancestors: object[] = [];

/** Overridden keys go last, since a JSON object has no order. */
function properties(value: any, { get }: Children): RawJson | undefined {
  let passed: any;
  let written = "";
  for (const key of Object.keys(value)) {
    const json = child(value[key], get(key), key);
    if (json === undefined) continue;

    // we write this key ourselves, skip in `JSON.stringify`
    passed ??= { ...value };
    passed[key] = undefined;

    // no JSON, so now nobody writes it
    if (json === "") continue;

    // keys need escaping too
    written = join(written, `${JSON.stringify(key)}:${json}`);
  }

  // nothing was overridden
  if (!passed) return undefined;

  const others = unbracket(stringify(passed));
  return `{${join(others, written)}}`;
}

/** Overridden items stay in place, since a JSON array has an order. */
function items(value: any[], { get }: Children): RawJson | undefined {
  let written = "";
  let next = 0;
  for (let index = 0; index < value.length; index++) {
    const json = child(value[index], get(index), index);
    if (json === undefined) continue;

    // `JSON.stringify` writes the items since the last overridden one
    if (next < index) written = join(written, unbracket(stringify(value.slice(next, index))));

    // like `JSON.stringify`, an item with no JSON is `null`
    written = join(written, json === "" ? "null" : json);
    next = index + 1;
  }

  // nothing was overridden
  if (!written) return undefined;

  const others = unbracket(stringify(value.slice(next)));
  return `[${join(written, others)}]`;
}

/**
 * Like `JSON.stringify`, but writes a `bigint` as a number instead of
 * {@link https://tc39.es/ecma262/#sec-serializejsonproperty throwing}.
 *
 * Returns `""` for a value with no JSON, such as a function. `undefined` would mean no override.
 */
function stringify(value: any): RawJson | "" {
  try {
    return (JSON.stringify(value) ?? "") as RawJson | "";
  } catch (error) {
    // an override instead of a replacer, so a `bigint` is always written the same way
    const json = child(value, bigintFallback);
    if (json !== undefined) return json;

    // it wasn't about a `bigint`
    throw error;
  }
}

const bigintFallback: Override = union(
  bigint,
  array(lazy(() => bigintFallback)),
  record(lazy(() => bigintFallback)),
);

function isObject(value: any): boolean {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function join(a: string, b: string): string {
  return a && b ? `${a},${b}` : a || b;
}

function unbracket(json: string): string {
  return json.slice(1, -1);
}
