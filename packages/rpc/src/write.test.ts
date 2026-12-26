import { expect, test, vi } from "vitest";

import {
  array,
  bigint,
  lazy,
  number,
  object,
  record,
  tagged,
  tuple,
  union,
  write,
  type Override,
} from "./write.js";

/** Represents a `serde_json::Value` in these tests, which can hold any JSON. */
const value: Override = union(bigint, number, array(lazy(() => value)), record(lazy(() => value)));

test("a float keeps its sign", () => {
  const data = { change: -0 };
  expect(JSON.stringify(data)).toBe('{"change":0}');
  expect(write(data, object([["change", number]]))).toBe('{"change":-0.0}');
});

test("a float past 2^53 isn't written as an integer", () => {
  expect(JSON.stringify(2 ** 60)).toBe("1152921504606847000");
  expect(write(2 ** 60, number)).toBe("1.152921504606847e+18");
});

test("a bigint keeps every digit", () => {
  expect(write(2n ** 60n, bigint)).toBe("1152921504606846976");
});

test("numbers are found anywhere in a serde_json::Value", () => {
  // unlike a struct, its type doesn't say where they are
  expect(write({ list: [5n, { change: -0 }] }, value)).toBe('{"list":[5,{"change":-0.0}]}');
});

test("an array keeps its order", () => {
  expect(write([1, -0, 2], array(number))).toBe("[1,-0.0,2]");
});

test("a tuple's items each have their own override", () => {
  expect(write([-0, -0], tuple(undefined, number))).toBe("[0,-0.0]");
});

test("map keys are escaped", () => {
  const changes = record(number);
  expect(write({ 'the "good" ore': -0 }, changes)).toBe(String.raw`{"the \"good\" ore":-0.0}`);
  expect(write({ "C:\\ore": -0 }, changes)).toBe(String.raw`{"C:\\ore":-0.0}`);

  // unescaped, this would be two keys
  expect(write({ 'copper":1,"iron': -0 }, changes)).toBe(String.raw`{"copper\":1,\"iron":-0.0}`);
});

test("a union's variants can share a key", () => {
  const amount = union(object([["amount", bigint]]), object([["amount", number]]));
  expect(write({ amount: 5n }, amount)).toBe('{"amount":5}');
  expect(write({ amount: -0 }, amount)).toBe('{"amount":-0.0}');
});

test("a tagged enum's variants don't share overrides", () => {
  const change = tagged("kind", [
    // a `u32`, which Serde can't read from `-0.0`
    ["Count", object([["by"]])],
    ["Rate", object([["by", number]])],
  ]);

  expect(write({ kind: "Count", by: -0 }, change)).toBe('{"kind":"Count","by":0}');
  expect(write({ kind: "Rate", by: -0 }, change)).toBe('{"kind":"Rate","by":-0.0}');
});

test("a flattened map leaves the declared keys alone", () => {
  const data = { count: -0, water: -0 };
  const levels = record(number);

  // nothing declares `count`, so the map gets it
  expect(write(data, object([], levels))).toBe('{"count":-0.0,"water":-0.0}');

  // now the struct declares it
  expect(write(data, object([["count"]], levels))).toBe('{"count":0,"water":-0.0}');

  // or another flattened field does, before or after the map
  const count = object([["count"]]);
  expect(write(data, object([], count, levels))).toBe('{"count":0,"water":-0.0}');
  expect(write(data, object([], levels, count))).toBe('{"count":0,"water":-0.0}');

  // or an enum's variant does
  const either = union(count, object([["size"]]));
  expect(write(data, object([], either, levels))).toBe('{"count":0,"water":-0.0}');
});

test("a key the type doesn't declare is still written", () => {
  expect(write({ count: 1, extra: 5n }, object([["count"]]))).toBe('{"count":1,"extra":5}');
});

test("a value without an override is read once, like JSON.stringify", () => {
  const todo = { title: "" };
  const read = vi.spyOn(todo, "title", "get").mockReturnValue("water plants");
  const data = { todo, change: -0 };

  // notably, -0 is 0 with JSON.stringify
  expect(JSON.stringify(data)).toBe('{"todo":{"title":"water plants"},"change":0}');
  expect(read).toHaveBeenCalledOnce();

  read.mockClear();
  const override = object([["todo"], ["change", number]]);
  expect(write(data, override)).toBe('{"todo":{"title":"water plants"},"change":-0.0}');
  expect(read).toHaveBeenCalledOnce();
});

test("toJSON is called once, like JSON.stringify", () => {
  const toJSON = vi.fn(() => "today");
  const todo = { due: { toJSON } };

  expect(JSON.stringify(todo)).toBe('{"due":"today"}');
  expect(toJSON).toHaveBeenCalledOnce();
  toJSON.mockClear();

  expect(write(todo, object([["due"]]))).toBe('{"due":"today"}');
  expect(toJSON).toHaveBeenCalledOnce();
  toJSON.mockClear();

  // now with the value override
  expect(write(todo, object([["due", value]]))).toBe('{"due":"today"}');
  expect(toJSON).toHaveBeenCalledOnce();
});

test("only what toJSON returns is sent, like JSON.stringify", () => {
  const trend = { change: -0, draft: true, toJSON: () => ({ change: -0 }) };

  // notably, -0 is 0 with JSON.stringify
  expect(JSON.stringify(trend)).toBe('{"change":0}');
  expect(write(trend)).toBe('{"change":0}');

  // now with the value override
  expect(write(trend, value)).toBe('{"change":-0.0}');
});

test("a cycle throws", () => {
  const todo: Record<string, unknown> = {};
  todo["parent"] = todo;
  expect(() => write(todo, value)).toThrow(TypeError);
});

test("the same object twice isn't a cycle", () => {
  const todo = { change: -0 };
  expect(write([todo, todo], value)).toBe('[{"change":-0.0},{"change":-0.0}]');
});
