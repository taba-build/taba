//! The files a client is made of.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, iter, mem,
    path::PathBuf,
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
        Declarations, Declaring, Origins, Printer,
        ts::{Comments, Ident, Ts},
    },
    FILE_MAP, FILE_SCRIPT, TestRunner, takes_request,
};

/// The npm package each module's files import.
const RPC: &str = "@taba-build/rpc";

/// The name a declarations file imports `@taba-build/rpc`'s `Result` as.
const RESULT: Ident = Ident("$Result");

/// The name a file imports `@taba-build/rpc`'s private export as.
const PRIVATE: Ident = Ident("$private");

/// One of a client's files, before `transform`.
pub(super) enum File<'a> {
    /// An `index.js`.
    Script(Program<'a>),

    /// An `index.d.ts`, and where each of its declarations comes from.
    Declarations { program: Program<'a>, origins: Origins },
}

impl File<'_> {
    pub(super) fn source_type(&self) -> SourceType {
        match self {
            Self::Script(_) => SourceType::mjs(),
            Self::Declarations { .. } => SourceType::d_ts(),
        }
    }
}

impl fmt::Display for File<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Script(program) => f.write_str(&Codegen::new().build(program).code),
            Self::Declarations { program, .. } => {
                let code = Codegen::new().build(program).code;
                writeln!(f, "{code}//# sourceMappingURL={FILE_MAP}")
            }
        }
    }
}

/// A Rust module's procedures, which get a directory of their own in the client.
pub(super) struct Module<'a> {
    /// Each name in its path, like `["game", "shop"]` for `game::shop`.
    path: Vec<&'static str>,

    /// Each procedure, by its function's name.
    pub(super) procedures: BTreeMap<Ident<'static>, &'a procedure::Declaration>,
}

impl Module<'_> {
    /// A module with no procedures.
    pub(super) fn new(path: Vec<&'static str>) -> Self {
        Self { path, procedures: BTreeMap::new() }
    }

    /// Its directory inside the client, like `game/shop`.
    pub(super) fn dir(&self) -> PathBuf {
        self.path.iter().collect()
    }

    /// Its `index.js`, a function calling each procedure through `@taba-build/rpc`.
    pub(super) fn script<'a>(&self, ts: Ts<'a>) -> File<'a> {
        let mut comments = Comments::default();
        let mut body = vec![import_private(ts)];
        for (&function, procedure) in &self.procedures {
            body.push(caller(ts, &mut comments, function, procedure));
        }

        File::Script(ts.program(SourceType::mjs(), comments, body))
    }

    /// Its `index.d.ts`, declaring each procedure's function.
    pub(super) fn declarations<'a>(&self, ts: Ts<'a>) -> File<'a> {
        let mut printer = Printer::new(ts);
        let interfaces = self.procedures.values().map(|procedure| options(procedure));
        let names: BTreeSet<_> = iter::once((Ident("Result"), RESULT)).chain(interfaces).collect();
        let names = names.into_iter().map(|(imported, local)| ts.specifier(imported.0, local));
        let types = format!("{}{FILE_SCRIPT}", "../".repeat(self.path.len()));
        let imports = [ts.import_type(names, RPC), printer.import_types(&types)];
        let body = self
            .procedures
            .iter()
            .map(|(&function, procedure)| signature(&mut printer, function, procedure))
            .collect();

        declarations_file(printer, imports, body)
    }

    /// `export { buy as "game::Buy" } from "../game/index.js";`.
    ///
    /// Primarily for the `test` directory.
    fn exports<'a>(&self, ts: Ts<'a>) -> Statement<'a> {
        let procedures = self.procedures.iter();
        let names = procedures.map(|(&function, procedure)| (function, (procedure.named)().path()));
        ts.export_from(names, &format!("../{}/{FILE_SCRIPT}", self.path.join("/")))
    }
}

/// The client's `index.js`, exporting `@taba-build/rpc`'s `connect` as its default.
pub(super) fn root_script(ts: Ts<'_>) -> File<'_> {
    let body = [import_private(ts), export_connect(ts)];
    File::Script(ts.program(SourceType::mjs(), Comments::default(), body))
}

/// The client's `index.d.ts`, declaring every type in `types`, and `connect` if it `connects`.
pub(super) fn types_file<'a>(ts: Ts<'a>, types: &Declarations, connects: bool) -> File<'a> {
    let mut printer = Printer::new(ts);
    let types_import = printer.import_types(&format!("./{FILE_SCRIPT}"));
    let imports = if connects {
        vec![import_private(ts), types_import, export_connect(ts)]
    } else {
        vec![types_import]
    };

    let mut body = types.modules(&mut printer);
    let crates = types.crates();
    if !crates.is_empty() {
        body.push(ts.export_type(crates.into_iter().map(Ident)));
    }

    declarations_file(printer, imports, body)
}

fn declarations_file<'a>(
    mut printer: Printer<'a>,
    imports: impl IntoIterator<Item = Statement<'a>>,
    body: Vec<Statement<'a>>,
) -> File<'a> {
    let origins = mem::take(&mut printer.origins);
    File::Declarations { program: printer.program(imports, body), origins }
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
    printer.origin(&[function.0], named, Vec::new());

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

pub(super) fn procedures_script<'a>(ts: Ts<'a>, modules: &[Module]) -> File<'a> {
    let body = modules.iter().map(|module| module.exports(ts));
    File::Script(ts.program(SourceType::mjs(), Comments::default(), body))
}

pub(super) fn procedures_file<'a>(ts: Ts<'a>, modules: &[Module]) -> File<'a> {
    let body = modules.iter().map(|module| module.exports(ts)).collect();
    declarations_file(Printer::new(ts), [], body)
}

impl TestRunner {
    /// `export const mock = mocking(procedures);`
    pub(super) fn mock_script(self, ts: Ts<'_>) -> File<'_> {
        let mocking = Ident("mocking");
        let procedures = Ident("procedures");
        let mock = ts.call(ts.name(mocking), [ts.name(procedures)]);
        let body = [
            ts.import([ts.specifier(mocking.0, mocking)], &self.package()),
            ts.import([ts.namespace_import(procedures)], &format!("../{FILE_SCRIPT}")),
            self.export_replies(ts),
            ts.export(SPAN, ts.constant(Ident("mock"), mock)),
        ];

        File::Script(ts.program(SourceType::mjs(), Comments::default(), body))
    }

    /// `export declare const mock: Mock<typeof procedures>;`
    pub(super) fn mock_declarations(self, ts: Ts<'_>) -> File<'_> {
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

        declarations_file(Printer::new(ts), imports, body)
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
