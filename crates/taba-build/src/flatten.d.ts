/**
 * `#[serde(flatten)]` merges a field's keys into the surrounding object. Only TypeScript knows what
 * a generic field's keys are, so these types do the merging.
 *
 * Why not simply intersect the two? That breaks down once the field is a map. serde only gives a
 * map the leftover keys, while an index signature in TypeScript covers every key. Next to a map of
 * strings, `id: number` would have to be a string too. So we work out the named keys and the map
 * values separately, then join them.
 *
 * `extends unknown` is always true. It's there to split a union, so each variant of an enum is
 * merged alone.
 */

/** How TypeScript receives an object with flattened fields. */
export type Output<Declared, Parts extends unknown[]> = Expanded<
  JoinedOutput<Declared & KeysExceptMaps<Parts>, MapValue<Flattened<Parts[number]>>>
>;

/** How TypeScript may send an object with flattened fields. */
export type Input<Declared, Parts extends unknown[]> = Expanded<
  JoinedInput<Declared & KeysExceptMaps<Parts>, ValueForEveryMap<Parts>>
>;

/** Named keys and map keys share one object, so looking up either can find the other's value. */
type JoinedOutput<Named, Value> = [Value] extends [never] // no maps
  ? Named
  : Named extends unknown
    ? { [Key in keyof Named]: Named[Key] | Value } & { [key: string]: Value | Named[keyof Named] }
    : never;

/** TypeScript checks each key against either side of a union, which keeps the map's keys exact. */
type JoinedInput<Named, Value> = unknown extends Value // no maps
  ? Named
  : Named extends unknown
    ? Named[keyof Named] extends Value // the named keys fit the map
      ? Named & { [key: string]: Value }
      : Named | (Named & { [key: string]: Value })
    : never;

/** The named keys. A map has none. */
type KeysExceptMap<Part> = Part extends unknown
  ? KeysOrObject<{ [Key in keyof Part as string extends Key ? never : Key]: Part[Key] }>
  : never;

type KeysExceptMaps<Parts> = Parts extends [infer Part, ...infer Tail]
  ? KeysExceptMap<Flattened<Part>> & KeysExceptMaps<Tail>
  : unknown;

type MapValue<Part> = Part extends unknown
  ? string extends keyof Part // a map
    ? Part[string]
    : never
  : never;

/** serde reads a leftover key into every map, so its value has to fit all of them. */
type ValueForEveryMap<Parts> = Parts extends [infer Part, ...infer Tail]
  ? ValueOrUnknown<MapValue<Flattened<Part>>> & ValueForEveryMap<Tail>
  : unknown;

type ValueOrUnknown<Value> = [Value] extends [never] ? unknown : Value;

/** serde only flattens objects and unit variants, and `null` adds no keys. */
type Flattened<Part> = Part extends null
  ? object
  : Part extends string
    ? UnitVariant<Part>
    : Part extends boolean | number | unknown[]
      ? never
      : Part;

/** serde flattens a unit variant `"A"` as `{ A: null }`, and refuses any other string. */
type UnitVariant<Name extends string> = string extends Name ? never : Record<Name, null>;

/** Only for hovers and errors, which would show intersections otherwise. */
type Expanded<T> = T extends unknown ? { [Key in keyof T]: T[Key] } : never;

/** Only for hovers. Without it, an `Option` of a map shows the same object twice. */
type KeysOrObject<Keys> = [keyof Keys] extends [never] ? object : Keys;
