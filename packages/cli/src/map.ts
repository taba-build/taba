import { addSegment, GenMapping, toEncodedMap } from "@jridgewell/gen-mapping";
import { parseSync, Visitor } from "oxc-parser";
import type { Location, Origin } from "./client.ts";

export function map(
  text: string,
  origins: Record<string, Origin>,
  source: (at: Location) => string,
): string {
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

  const namespaces: string[] = [];
  let keys: ArrayIterator<Location | null> | undefined;
  new Visitor({
    ExportNamedDeclaration({ start, declaration }) {
      if (!declaration || !("id" in declaration) || declaration.id?.type !== "Identifier") return;

      const { id } = declaration;
      const fullName = [...namespaces, id.name].join(".");
      const origin = origins[fullName];
      keys = origin?.keys.values();

      // go-to-definition only lands on the Rust type if `export` and the name both link to it
      link(start, origin?.name);
      link(id.start, origin?.name);
    },
    TSPropertySignature({ key }) {
      link(key.start, keys?.next().value);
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

function lineStartOffsets(text: string): number[] {
  // doc comments can hold any line ending, see https://tc39.es/ecma262/#sec-line-terminators
  const breaks = text.matchAll(/\r\n|[\n\r\u2028\u2029]/g);
  return [0, ...breaks.map((it) => it.index + it[0].length)];
}
