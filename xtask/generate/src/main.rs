//! Taba's generated files, written from the repo root.

mod game;

use std::{
    collections::BTreeSet,
    fs,
    io::{self, Error, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
};

use taba::{
    __private::rpc::Batch,
    rpc::{Frame, SessionId},
};
use taba_build::{TypeScript, bundle};

/// Where the rpc package's wire types go, from the repo root.
const WIRE: &str = "packages/rpc/src/taba";

fn main() -> io::Result<()> {
    let injected = bundle("crates/taba-tauri/src/injected.ts").map_err(Error::other)?;
    let files = [
        ("crates/taba-tauri/src/injected.js", injected),
        ("xtask/generate/conformance/cases.ts", game::cases().to_string()),
    ];

    for (path, contents) in &files {
        let path = Path::new(path);
        write(path, formatted(path, contents)?.as_bytes())?;
    }

    // like an app would, formatted like the rest
    let wire = TypeScript::new(WIRE).output::<Frame>().input::<Batch>().both::<SessionId>();
    for client in [wire, game::client()] {
        client.transform(formatted).write().map_err(Error::other)?;
    }

    let clients = [WIRE, game::CLIENT].map(|dir| format!("{dir}/**"));
    let files = files.iter().map(|(path, _)| *path);
    let paths: BTreeSet<_> = files.chain(clients.iter().map(String::as_str)).collect();
    let lines: String = paths.iter().map(|path| format!("{path} linguist-generated\n")).collect();
    let attributes = format!("# written by `cargo xtask generate`\n{lines}");
    write(Path::new(".gitattributes"), attributes.as_bytes())
}

/// Writes `contents` to `path` if they changed.
///
/// Cargo rebuilds on a new mtime, even with the same bytes.
fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|current| current == contents) {
        return Ok(());
    }
    fs::write(path, contents)
}

/// `contents` formatted by oxfmt for `path`.
fn formatted(path: &Path, contents: &str) -> io::Result<String> {
    let mut oxfmt = oxfmt();
    oxfmt.arg("--stdin-filepath").arg(path);
    let mut child = oxfmt.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().expect("stdin is piped");

    // on its own thread, see https://doc.rust-lang.org/std/process/index.html#handling-io
    let (output, fed) = thread::scope(|scope| {
        let feed = scope.spawn(move || stdin.write_all(contents.as_bytes()));
        let output = child.wait_with_output();
        (output, feed.join().expect("writing stdin doesn't panic"))
    });

    let output = output?;
    if output.status.success() {
        fed?;
        String::from_utf8(output.stdout).map_err(Error::other)
    } else {
        Err(Error::other(format!("{oxfmt:?} failed with {}", output.status)))
    }
}

/// The repo's oxfmt, through its `fmt` script.
fn oxfmt() -> Command {
    let mut oxfmt = Command::new("pnpm");
    oxfmt.args(["--silent", "run", "fmt"]);
    oxfmt
}
