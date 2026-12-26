//! The files a client is made of.

use std::{
    collections::{BTreeMap, BTreeSet},
    iter,
};

use taba::__private::{
    procedure::{self, ReplyShape},
    typescript::{Optionality, Shape},
};
use taba_rolldown::oxc::{
    ast::ast::{Program, Statement},
    codegen::{Codegen, Context, Gen},
    span::{SPAN, SourceType},
};

use super::{
    super::{
        Declarations, DeclarationsFile, Declaring, Origins, Printer, Utility,
        ts::{Comments, Ident, Ts},
    },
    Dir, FILE_SCRIPT, PRIVATE_DIR, TestRunner, takes_request,
};

/// The npm package each module's files import.
const RPC: &str = "@taba-build/rpc";

/// The name a declarations file imports `@taba-build/rpc`'s `Result` as.
const RESULT: Ident = Ident("$Result");

/// The name a file imports `@taba-build/rpc`'s private export as.
const PRIVATE: Ident = Ident("$private");

/// A directory's `index.js` and `index.d.ts`.
pub(super) struct Files<'a> {
    /// `None` if the directory only has types.
    pub(super) script: Option<Program<'a>>,

    pub(super) declarations: DeclarationsFile<'a>,
}

/// A Rust module's procedures, which get a directory of their own in the client.
pub(super) struct Module<'a> {
    pub(super) dir: Dir,

    /// Each procedure, by its function's name.
    pub(super) procedures: BTreeMap<Ident<'static>, &'a procedure::Declaration>,
}

impl Module<'_> {
    /// A module with no procedures.
    pub(super) fn new(dir: Dir) -> Self {
        Self { dir, procedures: BTreeMap::new() }
    }

    pub(super) fn files<'a>(&self, ts: Ts<'a>) -> Files<'a> {
        Files { script: Some(self.script(ts)), declarations: self.declarations(ts) }
    }

    /// Its `index.js`, a function calling each procedure through `@taba-build/rpc`.
    fn script<'a>(&self, ts: Ts<'a>) -> Program<'a> {
        let mut comments = Comments::default();
        let mut body = vec![import_private(ts)];
        for (&function, procedure) in &self.procedures {
            body.push(caller(ts, &mut comments, function, procedure));
        }

        ts.program(SourceType::mjs(), comments, body)
    }

    /// Its `index.d.ts`, declaring each procedure's function.
    fn declarations<'a>(&self, ts: Ts<'a>) -> DeclarationsFile<'a> {
        let mut printer = Printer::new(ts);
        let interfaces = self.procedures.values().map(|procedure| options(procedure));
        let names: BTreeSet<_> = iter::once((Ident("Result"), RESULT)).chain(interfaces).collect();
        let names = names.into_iter().map(|(imported, local)| ts.specifier(imported.0, local));
        let types = format!("{}{FILE_SCRIPT}", "../".repeat(self.dir.0.len()));
        let imports = [ts.import_type(names, RPC), printer.import_types(&types)];
        let body = self
            .procedures
            .iter()
            .map(|(&function, procedure)| signature(&mut printer, function, procedure))
            .collect();

        printer.finish(imports, body)
    }

    /// `export { buy as "game::Buy" } from "../game/index.js";`.
    ///
    /// Primarily for the `test` directory.
    fn exports<'a>(&self, ts: Ts<'a>) -> Statement<'a> {
        let procedures = self.procedures.iter();
        let names = procedures.map(|(&function, procedure)| (function, (procedure.named)().path()));
        ts.export_from(names, &format!("../{}", self.dir.file(FILE_SCRIPT)))
    }
}

/// The root directory's files, and the utility types they import.
pub(super) fn root_files<'a>(
    ts: Ts<'a>,
    types: &Declarations,
    connects: bool,
) -> BTreeMap<Dir, Files<'a>> {
    // only procedures need a connection
    let script = connects.then(|| {
        let body = [import_private(ts), export_connect(ts)];
        ts.program(SourceType::mjs(), Comments::default(), body)
    });

    let mut printer = Printer::new(ts);
    let mut imports = Vec::new();
    let mut body = Vec::new();
    if connects {
        imports.push(import_private(ts));
        body.push(export_connect(ts));
    }

    imports.push(printer.import_types(&format!("./{FILE_SCRIPT}")));
    body.extend(types.modules(&mut printer));

    // each crate is a namespace, which other files import to use `$.app.Foo`
    let crates = types.crates();
    if !crates.is_empty() {
        body.push(ts.export_type(crates.into_iter().map(Ident)));
    }

    let mut files = BTreeMap::new();
    for &utility in &printer.utilities {
        imports.push(utility.import(ts));
        files.insert(utility.dir(), utility.files(ts));
    }

    let declarations = printer.finish(imports, body);
    files.insert(Dir::default(), Files { script, declarations });
    files
}

impl Utility {
    fn dir(self) -> Dir {
        Dir(vec![PRIVATE_DIR, self.name().0])
    }

    /// `import type * as $flatten from "./$private/$flatten/index.js";`, for the root directory.
    fn import(self, ts: Ts<'_>) -> Statement<'_> {
        let source = format!("./{}", self.dir().file(FILE_SCRIPT));
        ts.import_type([ts.namespace_import(self.name())], &source)
    }

    fn files(self, ts: Ts<'_>) -> Files<'_> {
        let program = ts.parse(self.source());
        Files { script: None, declarations: DeclarationsFile { program, origins: Origins::new() } }
    }
}

/// `export declare function buy(request: ..., options?: $CallOptions): Promise<...>;`
fn signature<'a>(
    printer: &mut Printer<'a>,
    function: Ident<'a>,
    procedure: &procedure::Declaration,
) -> Statement<'a> {
    let ts = printer.ts;
    let named = (procedure.named)();
    let span = printer.comments.jsdoc(named.docs);
    printer.origin(function.0.to_owned(), named.location);

    // only a type's own declaration holds parameters or parts, so any `named` prints these
    let mut types = Declaring::new(printer, named);

    let request = takes_request(procedure).then(|| {
        let request = types.ty(&Shape::Reference(procedure.named, &[]));
        ts.parameter(Ident("request"), Optionality::Required, request)
    });

    let (ReplyShape::Once(value) | ReplyShape::AsyncIter(value)) = procedure.reply;
    let value = ts.reference(RESULT, [types.ty(value), types.ty(procedure.error)]);
    let returned = match procedure.reply {
        ReplyShape::Once(_) => ts.reference(Ident("Promise"), [value]),
        ReplyShape::AsyncIter(_) => {
            ts.reference(Ident("AsyncGenerator"), [value, ts.void(), ts.undefined()])
        }
    };

    // `AsyncIteratorOptions` requires its signal
    let optionality = match procedure.reply {
        ReplyShape::Once(_) => Optionality::Optional,
        ReplyShape::AsyncIter(_) => Optionality::Required,
    };

    let (_, interface) = options(procedure);
    let options = ts.parameter(Ident("options"), optionality, ts.reference(interface, []));
    let parameters = request.into_iter().chain([options]);

    ts.export(span, ts.declare_function(function, parameters, returned))
}

/// `import { "private: ..." as $private } from "@taba-build/rpc/__private/0.0.2";`
fn import_private(ts: Ts<'_>) -> Statement<'_> {
    let name = "private: not bound by semver, breaks every release. on purpose.";
    // taba-build's version, so a package from another release fails to resolve
    let specifier = format!("{RPC}/__private/{}", env!("CARGO_PKG_VERSION"));
    ts.import([ts.specifier(name, PRIVATE)], &specifier)
}

/// `export default $private.default;`
fn export_connect(ts: Ts<'_>) -> Statement<'_> {
    ts.export_default(ts.member(ts.name(PRIVATE), Ident("default")))
}

/// `export const buy = (request, options) => $private.call("game::Buy", request, options);`
fn caller<'a>(
    ts: Ts<'a>,
    comments: &mut Comments,
    function: Ident<'a>,
    procedure: &procedure::Declaration,
) -> Statement<'a> {
    let span = comments.jsdoc(&[&format!("@type {{{}}}", declared(ts, function))]);
    let takes_request = takes_request(procedure);
    let request = Ident("request");
    let options = Ident("options");
    let sent = if takes_request { ts.name(request) } else { ts.null_literal() };
    let wire = ts.string_literal(&(procedure.named)().path());
    let method = match procedure.reply {
        ReplyShape::Once(_) => Ident("call"),
        ReplyShape::AsyncIter(_) => Ident("asyncIterator"),
    };

    let call = ts.call(ts.member(ts.name(PRIVATE), method), [wire, sent, ts.name(options)]);
    let parameters = takes_request.then_some(request).into_iter().chain([options]);

    ts.export(span, ts.constant(function, ts.arrow(parameters, call)))
}

/// `typeof import("./index.js").buy`, which TypeScript reads from the declarations file beside it.
fn declared(ts: Ts<'_>, function: Ident) -> String {
    let mut codegen = Codegen::new();
    let declared = ts.typeof_import(&format!("./{FILE_SCRIPT}"), function);
    declared.print(&mut codegen, Context::default());
    codegen.into_source_text()
}

/// The `@taba-build/rpc` interface a procedure's options take, and its name in a declarations file.
fn options(procedure: &procedure::Declaration) -> (Ident<'static>, Ident<'static>) {
    match procedure.reply {
        ReplyShape::Once(_) => (Ident("CallOptions"), Ident("$CallOptions")),
        ReplyShape::AsyncIter(_) => (Ident("AsyncIteratorOptions"), Ident("$AsyncIteratorOptions")),
    }
}

/// Exports every procedure, so the mocks can import them.
pub(super) fn test_files<'a>(ts: Ts<'a>, modules: &[Module]) -> Files<'a> {
    let exports = || modules.iter().map(|module| module.exports(ts));
    Files {
        script: Some(ts.program(SourceType::mjs(), Comments::default(), exports())),
        declarations: Printer::new(ts).finish([], exports().collect()),
    }
}

impl TestRunner {
    pub(super) fn files(self, ts: Ts<'_>) -> Files<'_> {
        Files { script: Some(self.script(ts)), declarations: self.declarations(ts) }
    }

    /// `export const mock = mocking(procedures);`
    fn script(self, ts: Ts<'_>) -> Program<'_> {
        let mocking = Ident("mocking");
        let procedures = Ident("procedures");
        let mock = ts.call(ts.name(mocking), [ts.name(procedures)]);
        let body = [
            ts.import([ts.specifier(mocking.0, mocking)], &self.package()),
            ts.import([ts.namespace_import(procedures)], &format!("../{FILE_SCRIPT}")),
            self.export_replies(ts),
            ts.export(SPAN, ts.constant(Ident("mock"), mock)),
        ];

        ts.program(SourceType::mjs(), Comments::default(), body)
    }

    /// `export declare const mock: Mock<typeof procedures>;`
    fn declarations(self, ts: Ts<'_>) -> DeclarationsFile<'_> {
        let interface = Ident("Mock");
        let procedures = Ident("procedures");
        let imports = [
            ts.import_type([ts.specifier(interface.0, interface)], &self.package()),
            ts.import_type([ts.namespace_import(procedures)], &format!("../{FILE_SCRIPT}")),
        ];
        let mock = ts.reference(interface, [ts.type_query(procedures)]);
        let body = vec![
            self.export_replies(ts),
            ts.export(SPAN, ts.declare_constant(Ident("mock"), mock)),
        ];

        Printer::new(ts).finish(imports, body)
    }

    /// `export { err, ok, panic } from "@taba-build/rpc/vitest";`
    fn export_replies(self, ts: Ts<'_>) -> Statement<'_> {
        ts.export_from(["err", "ok", "panic"].map(|name| (Ident(name), name)), &self.package())
    }

    /// Where its mocks come from, like `@taba-build/rpc/vitest`.
    fn package(self) -> String {
        format!("{RPC}/{}", self.slug())
    }
}
