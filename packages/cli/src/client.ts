import type { taba, taba_build } from "#taba/index.js";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { version } from "./version.ts";

type Client = taba_build.typescript.client.Client;
export type Location = taba.typescript.Location;
export type Origin = taba_build.typescript.Origin;

export async function readClient(taba: string): Promise<Client> {
  const json = await readFile(join(taba, "client.json"), "utf8").catch((cause: unknown) => {
    throw new Error("the build script didn't output a taba client", { cause });
  });

  const client = JSON.parse(json) as Client;

  // all public workspace packages share a version
  if (client.version !== version) {
    throw new Error(`taba-build ${client.version} needs the same @taba-build/cli, not ${version}`);
  }

  return client;
}
