import { dirname } from "node:path";
import { x } from "tinyexec";

interface CargoMetadata {
  packages: Package[];
  resolve: Resolve;
}

interface Package {
  name: string;
  version: string;
  manifest_path: string;
}

interface Resolve {
  root: string | null;
}

export interface Crates {
  /** Null in a virtual workspace. */
  rootPackage: string | null;
  crateDir(name: string, version: string): string;
}

export async function readCrates(root: string, manifest?: string): Promise<Crates> {
  const metadata = await cargo(root, [
    "metadata",
    "--format-version=1",

    // don't download crates only other platforms use
    "--filter-platform=host-tuple",

    ...manifestPath(manifest),
  ]);

  const { packages, resolve } = JSON.parse(metadata) as CargoMetadata;
  return {
    rootPackage: resolve.root,
    crateDir(name, version) {
      const found = packages.find((it) => it.name === name && it.version === version);
      return dirname(found!.manifest_path);
    },
  };
}

function manifestPath(manifest: string | undefined): string[] {
  return manifest === undefined ? [] : ["--manifest-path", manifest];
}

/** Get output of passed cargo command, leaving stderr to terminal. */
async function cargo(cwd: string, args: string[]): Promise<string> {
  const { exitCode, stdout } = await x("cargo", args, {
    nodeOptions: { cwd, stdio: ["ignore", "pipe", "inherit"] },
  });
  if (exitCode !== 0) throw new Error(`cargo ${args[0]} failed`);
  return stdout;
}
