//! Taba's generated files, written from the repo root.

mod game;

use std::{
    collections::BTreeSet,
    fmt::{self, Display},
    fs,
    io::{self, Error, Write},
    iter,
    path::Path,
    process::{Command, Stdio},
    thread,
};

use serde::Deserialize;
use taba::{
    __private::rpc::Batch,
    rpc::{Frame, SessionId},
};
use taba_build::{__private::RoundTrip, TypeScript};

/// Where the rpc package's wire types go, from the repo root.
const WIRE: &str = "packages/rpc/src/taba";

/// Where the conformance cases go, from the repo root.
const CASES: &str = "xtask/generate/conformance/cases.ts";

/// Where the conformance round trips go, from the repo root.
const ROUND_TRIPS: &str = "xtask/generate/conformance/round-trips.txt";

fn main() -> io::Result<()> {
    let cases = game::cases();
    let path = Path::new(CASES);
    write(path, formatted(path, &cases.to_string())?.as_bytes())?;
    write(Path::new(ROUND_TRIPS), round_trips(cases.round_trips())?.as_bytes())?;

    // like an app would, formatted like the rest
    let wire = TypeScript::new(WIRE).output::<Frame>().input::<Batch>().both::<SessionId>();
    for client in [wire, game::client()] {
        client.transform(formatted).write().map_err(Error::other)?;
    }

    let clients = [WIRE, game::CLIENT].map(|dir| format!("{dir}/**"));
    let files = [CASES, ROUND_TRIPS];
    let paths: BTreeSet<_> = clients.iter().map(String::as_str).chain(files).collect();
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
    let mut oxfmt = Command::new("pnpm");
    oxfmt.args(["--silent", "run", "fmt", "--stdin-filepath"]).arg(path);
    piped(oxfmt, contents)
}

/// `trips` as [`ROUND_TRIPS`] shows them.
fn round_trips(trips: &[RoundTrip]) -> io::Result<String> {
    let mut script = Command::new("pnpm");
    script.args(["--silent", "--filter", "xtask", "run", "round-trips"]);
    let replies: Vec<_> = trips.iter().map(|trip| &trip.json).collect();
    let stdout = piped(script, &serde_json::to_string(&replies).expect("strings serialize"))?;
    let parsed: Vec<Parsed> = serde_json::from_str(&stdout).map_err(Error::other)?;

    let views = iter::zip(trips, &parsed).map(|(rust, ts)| view(rust, ts).to_string());
    Ok(views.collect::<Vec<_>>().join("\n"))
}

/// What TypeScript holds after parsing a reply, and the JSON it writes back.
#[derive(Deserialize)]
struct Parsed {
    inspect: String,
    json: String,
}

fn view(rust: &RoundTrip, ts: &Parsed) -> impl Display {
    fmt::from_fn(move |f| {
        writeln!(f, "{}", rust.name)?;
        writeln!(f, "  Rust        {}", rust.value)?;
        writeln!(f, "  JSON        {}", rust.json)?;
        writeln!(f, "  TypeScript  {}", ts.inspect)?;
        writeln!(f, "  JSON        {}", ts.json)?;
        writeln!(f, "  Rust        {}", (rust.read)(&ts.json))
    })
}

/// What `command` prints, with `input` on its stdin.
fn piped(mut command: Command, input: &str) -> io::Result<String> {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take().expect("stdin is piped");

    // on its own thread, see https://doc.rust-lang.org/std/process/index.html#handling-io
    let (output, fed) = thread::scope(|scope| {
        let feed = scope.spawn(move || stdin.write_all(input.as_bytes()));
        let output = child.wait_with_output();
        (output, feed.join().expect("writing stdin doesn't panic"))
    });

    let output = output?;
    if output.status.success() {
        fed?;
        String::from_utf8(output.stdout).map_err(Error::other)
    } else {
        Err(Error::other(format!("{command:?} failed with {}", output.status)))
    }
}
