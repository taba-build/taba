import { relative } from "node:path";
import { x } from "tinyexec";
import type { Command } from "./config.ts";

export async function formatStdin(
  root: string,
  [program, ...args]: Command,
  path: string,
  text: string,
): Promise<string> {
  const { exitCode, stdout, stderr } = await x(program, [...args, relative(root, path)], {
    nodeOptions: { cwd: root },
    stdin: text,
  });
  if (exitCode !== 0) throw new Error(`${program} failed on ${relative(root, path)}\n${stderr}`);
  return stdout;
}

export async function formatAfter(root: string, [program, ...args]: Command): Promise<void> {
  await x(program, args, { nodeOptions: { cwd: root, stdio: "inherit" }, throwOnError: true });
}
