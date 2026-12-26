import { addSegment, GenMapping, toEncodedMap } from "@jridgewell/gen-mapping";
import { parseSync, type PropertyKey, Visitor } from "oxc-parser";
import type { Location, Origins } from "./client.ts";

export function map(text: string, origins: Origins, source: (at: Location) => string): string {
  const map = new GenMapping({ file: "index.d.ts" });
  const lineStarts = lineStartOffsets(text);
  const position = (offset: number) => {
    const line = lineStarts.findLastIndex((start) => start <= offset);
    return [line, offset - lineStarts[line]!] as const;
  };

  const link = (offset: number, at: Location | null | undefined) => {
    if (!at) return;

    // TypeScript takes a name with no link to the next one, so put an empty link right before it
    addSegment(map, ...position(offset - 1));

    // Rust counts lines and columns from 1, source maps from 0
    addSegment(map, ...position(offset), source(at), at.line - 1, at.column - 1);
  };

  // union members can share a key, so each use of a name takes its next location
  const unused = new Map(Object.entries(origins).map(([name, uses]) => [name, uses.values()]));
  const next = (name: string) => unused.get(name)?.next().value;

  const namespaces: string[] = [];
  let names: string[] = [];
  new Visitor({
    ExportNamedDeclaration({ start, declaration }) {
      if (!declaration || !("id" in declaration) || declaration.id?.type !== "Identifier") return;

      const { id } = declaration;
      const name = [...namespaces, id.name].join(".");
      const at = next(name);
      names = [name];

      // go-to-definition only lands on the Rust type if `export` and the name both link to it
      link(start, at);
      link(id.start, at);
    },
    TSPropertySignature({ key }) {
      // taba only writes keys inside exported types
      const name = keyName(names.at(-1)!, text, key);

      names.push(name);
      link(key.start, next(name));
    },
    "TSPropertySignature:exit"() {
      names.pop();
    },
    TSModuleDeclaration({ id }) {
      namespaces.push(text.slice(id.start, id.end));
    },
    "TSModuleDeclaration:exit"() {
      namespaces.pop();
    },
  }).visit(parseSync("index.d.ts", text).program);

  return JSON.stringify(toEncodedMap(map));
}

/** The name of `key` inside `outer`, like `app.Buy:item`. */
function keyName(outer: string, text: string, key: PropertyKey): string {
  // quoted keys
  const name = key.type === "Literal" ? key.value : text.slice(key.start, key.end);

  return `${outer}:${name}`;
}

function lineStartOffsets(text: string): number[] {
  // doc comments can hold any line ending, see https://tc39.es/ecma262/#sec-line-terminators
  const breaks = text.matchAll(/\r\n|[\n\r\u2028\u2029]/g);
  return [0, ...breaks.map((it) => it.index + it[0].length)];
}
