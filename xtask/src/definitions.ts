/**
 * Checks where go to definition and go to source definition take each name in
 * `xtask/generate/conformance/usage.ts`. Each `// ^` under a name says where, one comment per
 * definition.
 *
 * Run it through `cargo xtask lint`.
 */

import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, normalize, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { normalizeSpawnCommand } from "tinyexec";
import {
  createMessageConnection,
  StreamMessageReader,
  StreamMessageWriter,
} from "vscode-jsonrpc/node";

const REPO = fileURLToPath(new URL("../..", import.meta.url));
const USAGE = fileURLToPath(new URL("../generate/conformance/usage.ts", import.meta.url));

/** Where a definition is, as the language server sends it to a client without `linkSupport`. */
type Location = { uri: string; range: { start: { line: number; character: number } } };

function bail(message: string): never {
  console.error(message);
  process.exit(1);
}

/** Each name a `// ^` in `lines` points at, with its definitions as written, in order. */
function expectations(lines: string[]) {
  const comments: { line: number; character: number; method: string; definition: string }[] = [];
  let above = -1;
  for (const [line, text] of lines.entries()) {
    const marker = /^\s*\/\/\s*\^ (source )?(\S*)/.exec(text);
    if (marker) {
      const [{ length }, source, path = ""] = marker;
      const character = text.indexOf("^");
      const method = source ? "custom/textDocument/sourceDefinition" : "textDocument/definition";
      const definition = `${normalize(path)}${text.slice(length)}`;
      comments.push({ line: above, character, method, definition });
    } else {
      above = line;
    }
  }
  return [...Map.groupBy(comments, (comment) => comment.line)].flatMap(([line, onLine]) =>
    [...Map.groupBy(onLine, (comment) => comment.character)].flatMap(([character, atName]) =>
      [...Map.groupBy(atName, (comment) => comment.method)].map(([method, asked]) => ({
        position: { line, character },
        method,
        definitions: asked.map((comment) => comment.definition),
      })),
    ),
  );
}

/** A definition as a `// ^` writes it. */
function written({ uri, range: { start } }: Location): string {
  const file = fileURLToPath(uri);
  const text = readFileSync(file, "utf8").split("\n")[start.line] ?? "";
  const name = /^[\w$]*/.exec(text.slice(start.character))?.[0] ?? "";
  const marked = `${text.slice(0, start.character)}[${name}]`;
  return `${relative(dirname(USAGE), file)} ${marked.trimStart()}`;
}

// xtask's own `tsc`, which pnpm puts on a script's PATH
const { command, args, options } = normalizeSpawnCommand("tsc", ["--lsp", "--stdio"]);
const server = spawn(command, args, { ...options, stdio: "pipe" });
let stderr = "";
server.stderr.on("data", (chunk: Buffer) => (stderr += chunk));
const early = (code: number | null, signal: NodeJS.Signals | null) =>
  bail(`tsc --lsp exited with ${code ?? signal}:\n${stderr}`);
server.on("exit", early);

const connection = createMessageConnection(
  new StreamMessageReader(server.stdout),
  new StreamMessageWriter(server.stdin),
);
connection.listen();
const rootUri = pathToFileURL(dirname(USAGE)).href;
await connection.sendRequest("initialize", { processId: process.pid, rootUri, capabilities: {} });
await connection.sendNotification("initialized", {});

const usage = readFileSync(USAGE, "utf8");
const uri = pathToFileURL(USAGE).href;
const textDocument = { uri, languageId: "typescript", version: 1, text: usage };
await connection.sendNotification("textDocument/didOpen", { textDocument });

const mismatches: string[] = [];
for (const { position, method, definitions } of expectations(usage.split("\n"))) {
  const params = { textDocument: { uri }, position };
  const result = await connection.sendRequest<Location[] | null>(method, params);
  const actual = (result ?? []).map(written).join("\n  ");
  const expected = definitions.join("\n  ");
  if (actual !== expected) {
    const at = `${relative(REPO, USAGE)}:${position.line + 1}:${position.character + 1}`;
    mismatches.push(`${at} is defined at\n  ${actual || "nowhere"}\nnot\n  ${expected}`);
  }
}

server.off("exit", early);
server.kill();
if (mismatches.length > 0) bail(mismatches.join("\n\n"));
