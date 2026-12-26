import { readFile } from "node:fs/promises";
import { join, resolve } from "node:path";

/** `package.json > taba` */
export interface Config {
  /**
   * Path to the app's `Cargo.toml`.
   *
   * Without it, cargo looks in `package.json`'s directory and then each parent.
   */
  manifest?: string;

  /** Path to the directory the TypeScript goes in. */
  bindings: string;

  /** Deletes everything else in `bindings`. */
  prune?: boolean;

  format?: Format;
}

export interface Format {
  /** Run on each file's code, with its path as the last argument. */
  stdin?: Command;

  /** Run once every file is written. */
  after?: Command;
}

export type Command = [program: string, ...args: string[]];

export async function readConfig(root: string): Promise<Config> {
  const path = join(root, "package.json");
  const { taba } = JSON.parse(await readFile(path, "utf8")) as { taba?: Partial<Config> };

  if (!taba?.bindings) {
    throw new Error(`${path}: "taba" needs a "bindings" directory`);
  }

  const { format } = taba;
  if (format && !Array.isArray(format.stdin ?? format.after)) {
    throw new Error(`${path}: "format" needs a "stdin" or an "after" array`);
  }

  return { ...taba, bindings: resolve(root, taba.bindings) };
}
