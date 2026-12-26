# @taba-build/cli

The command line for [Taba](https://github.com/taba-build/taba). `taba sync` brings the TypeScript
your Rust app generates into your frontend.

Tell it where in your `package.json`:

```json
{
  "scripts": {
    "bindings": "taba sync"
  },
  "taba": {
    "manifest": "src-tauri/Cargo.toml",
    "bindings": "src/bindings",
    "format": { "stdin": ["oxfmt", "--stdin-filepath"] }
  }
}
```

- `manifest` is the `Cargo.toml` of the crate whose `build.rs` runs Taba. Without it, cargo looks
  for one from your `package.json`'s directory up.
- `bindings` is the directory the TypeScript goes in. A dedicated directory is strongly recommended.
- `format` is the command that formats the TypeScript, [explained below](#formatting).
- `prune` removes everything else in `bindings` when it's `true`, **including files you put there**.

## Formatting

Most formatters can read a file's code on stdin and print it formatted:

```json
"format": { "stdin": ["oxfmt", "--stdin-filepath"] }
"format": { "stdin": ["prettier", "--stdin-filepath"] }
"format": { "stdin": ["biome", "format", "--stdin-file-path"] }
```

Taba adds the file's path to the end, so your formatter knows the language and finds your config.

If yours can't, give Taba a command to run after it writes the files:

```json
"format": { "after": ["pnpm", "run", "fmt"] }
```

`stdin` is recommended because it only writes the files that changed.
