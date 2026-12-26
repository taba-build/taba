import { join } from "node:path";
import { readCrates, runBuildScript } from "./cargo.ts";
import { readConfig } from "./config.ts";
import { place } from "./place.ts";

/** Builds the app's Rust, then copies its TypeScript to where the `package.json` in `root` says. */
export async function sync(root: string): Promise<void> {
  const config = await readConfig(root);
  const crates = await readCrates(root, config.manifest);
  const outDir = await runBuildScript(root, config.manifest, crates.rootPackage);
  await place(root, config, join(outDir, "taba"), crates);
}
