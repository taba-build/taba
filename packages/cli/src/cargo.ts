import { dirname, join } from "node:path";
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

type CargoCheckDiagnostic =
  | {
      reason: "build-script-executed";
      package_id: string;
      out_dir: string;
      env: [name: string, value: string][];
    }
  | { reason: "compiler-artifact" | "compiler-message" | "build-finished" };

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

/** Runs the app's build script if anything it uses changed, and returns where it wrote its client. */
export async function runBuildScript(
  root: string,
  manifest: string | undefined,
  rootPackage: string | null,
): Promise<string> {
  const args = ["--message-format=json-render-diagnostics", ...manifestPath(manifest)];
  const messages = await cargo(root, ["check", ...args]);
  const script = messages
    .split("\n")
    // proc macros can print here too
    .filter((line) => line.startsWith("{"))
    .map((line) => JSON.parse(line) as CargoCheckDiagnostic)
    .filter((message) => message.reason === "build-script-executed")
    .find((message) => message.package_id === rootPackage);

  if (!script) throw new Error(`${manifest ?? "the nearest Cargo.toml"} has no build script`);

  const client = new Map(script.env).get("TABA_CLIENT");
  if (!client) throw new Error("the build script didn't output a taba client");
  return join(script.out_dir, client);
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
