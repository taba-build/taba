import { lstat, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join, relative, sep } from "node:path";
import type { Crates } from "./cargo.ts";
import { type Location, readClient } from "./client.ts";
import type { Config } from "./config.ts";
import { formatAfter, formatStdin } from "./format.ts";
import { map } from "./map.ts";

/** Copies the client taba-build wrote in `taba` to `bindings`, formatted and with its maps. */
export async function place(
  root: string,
  { bindings, prune, format }: Config,
  taba: string,
  crates: Crates,
): Promise<void> {
  const { scripts, declarations } = await readClient(taba);

  // format everything before writing, so a failed formatter leaves `bindings` alone
  const generated = [...scripts, ...Object.keys(declarations)].map(async (file) => {
    const text = await readFile(join(taba, "bindings", file), "utf8");
    if (!format?.stdin) return { file, text };
    return { file, text: await formatStdin(root, format.stdin, join(bindings, file), text) };
  });
  const files = await Promise.all(generated);

  await mkdir(bindings, { recursive: true });

  // prune before writing, for case-insensitive systems
  if (prune) {
    const maps = Object.keys(declarations).map((file) => join(bindings, `${file}.map`));
    await removeExcept(bindings, [...files.map(({ file }) => join(bindings, file)), ...maps]);
  }

  for (const { file, text } of files) await write(bindings, file, text);

  // format before making the maps, since it can move lines
  if (format?.after) await formatAfter(root, format.after);

  for (const { file, text } of files) {
    const origins = declarations[file];
    if (!origins) continue;

    const path = join(bindings, file);
    const source = (at: Location) => {
      const rust = join(crates.crateDir(at.package, at.version), at.file);
      return relative(dirname(path), rust).replaceAll(sep, "/");
    };

    // `after` formats the files on disk, so read them again
    const formatted = format?.after ? await readFile(path, "utf8") : text;
    await write(bindings, `${file}.map`, map(formatted, origins, source));
  }
}

/** Removes symlinks instead of following them, so what they point to stays. */
async function removeExcept(dir: string, keep: string[]): Promise<void> {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isFile() && keep.includes(path)) continue;

    if (entry.isDirectory() && keep.some((file) => file.startsWith(path + sep))) {
      await removeExcept(path, keep);
    } else {
      // ignore missing files
      await rm(path, { recursive: true, force: true });
    }
  }
}

/** Leaves an unchanged file alone, so nothing watching it reloads. */
async function write(bindings: string, file: string, text: string): Promise<void> {
  let path = bindings;
  for (const name of file.split("/")) {
    path = join(path, name);

    // replace symlinks instead of writing to what they point to
    const stats = await lstat(path).catch(() => undefined);
    if (stats?.isSymbolicLink()) await rm(path, { force: true });
  }

  const current = await readFile(path, "utf8").catch(() => undefined);
  if (current === text) return;
  await mkdir(dirname(path), { recursive: true });
  await writeFile(path, text);
}
