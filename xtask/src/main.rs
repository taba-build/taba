//! Taba's repo tasks

use std::{
    io::{self, Error},
    process::Command,
};

use clap::{Parser, Subcommand};

mod mdbook;
mod pnpm;
mod rustdoc;

/// Our MSRV's nightly, for nightly-only rustfmt and rustdoc settings.
const MSRV_NIGHTLY: &str = "+nightly-2026-02-28";

#[derive(Parser)]
enum Xtask {
    /// Run all formatters, or check them.
    Fmt {
        /// Check instead of write.
        #[arg(long)]
        check: bool,
    },

    /// Run all linters.
    Lint,

    /// Run all tests.
    Test,

    /// Test compile errors (needs beta Rust toolchain).
    Ui,

    /// Write all generated files.
    Generate,

    /// Build the site.
    Site,

    /// Write all generated files and run all checks.
    Ci {
        /// Skip checks that need another toolchain.
        #[arg(long)]
        prepared: bool,
    },

    /// Pin taba-rolldown to a Rolldown release, or see which fit an MSRV.
    #[command(subcommand)]
    Rolldown(Rolldown),
}

#[derive(Subcommand)]
enum Rolldown {
    /// Pin all Rolldown crates to the same version, and related Oxc version.
    Pin {
        /// The Rolldown version, e.g. `1.2.5`.
        version: String,
    },

    /// List Rolldown releases with the Oxc each requires and that Oxc's MSRV.
    Msrv,
}

fn main() {
    let result = match Xtask::parse() {
        Xtask::Fmt { check } => fmt(check),
        Xtask::Lint => lint(),
        Xtask::Test => test(),
        Xtask::Ui => ui(),
        Xtask::Generate => generate(),
        Xtask::Site => site(),
        Xtask::Ci { prepared } => ci(prepared),
        Xtask::Rolldown(Rolldown::Pin { version }) => pnpm::xtask("rolldown", &["pin", &version]),
        Xtask::Rolldown(Rolldown::Msrv) => pnpm::xtask("rolldown", &["msrv"]),
    };

    if let Err(error) = result {
        eprintln!("xtask error: {error}");
        std::process::exit(1);
    }
}

fn run(mut command: Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!("{command:?} failed with {status}")))
    }
}

fn fmt(check: bool) -> io::Result<()> {
    let mut rustfmt = Command::new("cargo");
    rustfmt.arg(MSRV_NIGHTLY);
    rustfmt.args(["fmt", "--all"]); // otherwise only the current dir's crate
    let mut oxfmt = vec![];
    if check {
        rustfmt.arg("--check");
        oxfmt.push("--check");
    }

    run(rustfmt)?;
    pnpm::run("fmt", &oxfmt)
}

fn lint() -> io::Result<()> {
    let mut clippy = Command::new("cargo");
    clippy.args([
        "clippy",
        "--workspace",
        "--all-targets",
        "--all-features",
        "--locked",
        "--",
        "-D",
        "warnings",
    ]);
    run(clippy)?;

    let mut no_std = Command::new("cargo");
    no_std.args(["check", "--package", "taba", "--target", "x86_64-unknown-none", "--locked"]);
    run(no_std)?;

    pnpm::run("lint", &[])?;
    pnpm::run("typecheck", &[])?;
    pnpm::xtask("definitions", &[])?;
    pnpm::run("build", &[])
}

fn test() -> io::Result<()> {
    let mut test = Command::new("cargo");
    test.args(["test", "--workspace", "--all-features", "--locked"]);
    run(test)?;

    pnpm::run("test", &[])
}

/// Keeps rustc's errors helpful when someone misuses taba.
///
/// Uses beta for a 6 week heads up to adjust the test or improve the error.
fn ui() -> io::Result<()> {
    let mut ui = Command::new("cargo");
    ui.args(["+beta", "test", "--package", "taba", "--all-features", "--locked", "--test", "ui"]);
    run(ui)
}

fn generate() -> io::Result<()> {
    pnpm::install()?; // the generator formats with the repo's oxfmt
    let mut generate = Command::new("cargo");
    generate.args(["run", "--package", "generate", "--locked"]);
    generate.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    run(generate)?;

    pnpm::run("bindings", &[])
}

fn site() -> io::Result<()> {
    mdbook::build()?;
    rustdoc::build()
}

fn ci(prepared: bool) -> io::Result<()> {
    if !prepared {
        fmt(true)?; // nightly toolchain
        ui()?; // beta toolchain
    }

    generate()?;
    lint()?;
    test()
}
