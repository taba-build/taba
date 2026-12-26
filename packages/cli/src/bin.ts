#!/usr/bin/env node

import { program } from "commander";
import { sync } from "./sync.ts";
import { version } from "./version.ts";

program.name("taba").description("Brings your Serde types to TypeScript").version(version);

program
  .command("sync")
  .description("Update your TypeScript bindings to match your Rust code")
  .action(() => sync(process.cwd()));

try {
  await program.parseAsync();
} catch (error) {
  program.error(String(error));
}
