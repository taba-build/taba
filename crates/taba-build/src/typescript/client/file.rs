//! The files a client is made of.

use std::{
    collections::{BTreeMap, BTreeSet},
    iter, mem,
    path::PathBuf,
};

use taba::__private::{
    procedure::{self, ReplyShape},
    typescript::{Optionality, Shape},
};
use taba_rolldown::oxc::{
    allocator::Allocator,
    ast::ast::Statement,
    codegen::{Codegen, Context, Gen},
    span::{SPAN, SourceType},
};

use super::{
    super::{
        Declarations, Declaring, Origins, Printer,
        ts::{Comments, Ident, Ts},
    },
    MAP_FILE, RPC, SCRIPT_FILE,
    resolve::Refusal,
    takes_request,
};

/// The name a declarations file imports `@taba-build/rpc`'s `Result` as.
const RESULT: Ident = Ident("$Result");

/// The name a file imports `@taba-build/rpc`'s private export as.
const PRIVATE: Ident = Ident("$private");

/// One of a client's files, before `transform`.
pub(super) enum File {
    /// An `index.js`.
    Script(String),

    /// An `index.d.ts`, and where each of its declarations comes from.
    Declarations { text: String, origins: Origins },
}

/// A Rust module's procedures, which get a directory of their own in the client.
pub(super) struct Module<'a> {
    /// Each name in its path, like `["game", "shop"]` for `game::shop`.
    path: Vec<&'static str>,

    /// Each procedure, by its function's name.
    pub(super) procedures: BTreeMap<Ident<'a>, &'a procedure::Declaration>,
}

impl<'a> Module<'a> {
    /// A module with no procedures.
    pub(super) fn new(path: Vec<&'static str>) -> Self {
        Self { path, procedures: BTreeMap::new() }
    }

    /// Its directory inside the client, like `game/shop`.
    pub(super) fn dir(&self) -> PathBuf {
        self.path.iter().collect()
    }

    /// Its `index.js`, a function calling each procedure through `@taba-build/rpc`.
    pub(super) fn script(&self) -> File {
        let allocator = Allocator::default();
        let ts = Ts::new(&allocator);
        let mut comments = Comments::default();
        let mut body = vec![import_private(ts)];
        for (&function, procedure) in &self.procedures {
            body.push(caller(ts, &mut comments, function, procedure));
        }
        let program = ts.program(SourceType::mjs(), comments, body);
        File::Script(Codegen::new().build(&program).code)
    }

    /// Its `index.d.ts`, declaring each procedure's function.
    pub(super) fn declarations(&self) -> File {
        let allocator = Allocator::default();
        let mut printer = Printer::new(&allocator);
        let ts = printer.ts;
        let interfaces = self.procedures.values().map(|procedure| options(procedure));
        let names: BTreeSet<_> = iter::once((Ident("Result"), RESULT)).chain(interfaces).collect();
        let names = names.into_iter().map(|(imported, local)| ts.specifier(imported.0, local));
        let types = format!("{}{SCRIPT_FILE}", "../".repeat(self.path.len()));
        let imports = [printer.import_types(&types), ts.import_type(names, RPC)];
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
    fn exports(&self, ts: Ts<'a>) -> Statement<'a> {
        let procedures = self.procedures.iter();
        let names = procedures.map(|(&function, procedure)| (function, (procedure.named)().path()));
        ts.export_from(names, &format!("../{}/{SCRIPT_FILE}", self.path.join("/")))
    }
}

/// The client's `index.js`, exporting `@taba-build/rpc`'s `connect` as its default.
pub(super) fn root_script() -> File {
    let allocator = Allocator::default();
    let ts = Ts::new(&allocator);
    let body = [import_private(ts), export_connect(ts)];
    let program = ts.program(SourceType::mjs(), Comments::default(), body);
    File::Script(Codegen::new().build(&program).code)
}

/// The client's `index.d.ts`, declaring every type in `types`, and `connect` if it `connects`.
pub(super) fn types_file(
    types: &Declarations,
    connects: bool,
    refusals: &mut BTreeSet<Refusal>,
) -> File {
    let allocator = Allocator::default();
    let mut printer = Printer::new(&allocator);
    let ts = printer.ts;
    let mut imports = vec![printer.import_types(&format!("./{SCRIPT_FILE}"))];
    let body = types.modules(&mut printer);
    for &name in &printer.exports {
        if Ident::new(name.0).is_none() {
            refusals.insert(Refusal::Crate(name.0));
        }
    }

    if connects {
        imports.extend([import_private(ts), export_connect(ts)]);
    }

    declarations_file(printer, imports, body)
}

fn declarations_file<'a>(
    mut printer: Printer<'a>,
    imports: impl IntoIterator<Item = Statement<'a>>,
    body: Vec<Statement<'a>>,
) -> File {
    let origins = mem::take(&mut printer.origins);
    let code = Codegen::new().build(&printer.program(imports, body)).code;
    let text = format!("{code}//# sourceMappingURL={MAP_FILE}\n");
    File::Declarations { text, origins }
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
    let declared = ts.typeof_import(&format!("./{SCRIPT_FILE}"), function);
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

pub(super) fn procedures_script(modules: &[Module]) -> File {
    let allocator = Allocator::default();
    let ts = Ts::new(&allocator);
    let body = modules.iter().map(|module| module.exports(ts));
    let program = ts.program(SourceType::mjs(), Comments::default(), body);
    File::Script(Codegen::new().build(&program).code)
}

pub(super) fn procedures_file(modules: &[Module]) -> File {
    let allocator = Allocator::default();
    let printer = Printer::new(&allocator);
    let body = modules.iter().map(|module| module.exports(printer.ts)).collect();

    declarations_file(printer, [], body)
}

/// `export const mock = mocking(procedures);`
pub(super) fn mock_script(package: &str) -> File {
    let allocator = Allocator::default();
    let ts = Ts::new(&allocator);
    let mocking = Ident("mocking");
    let procedures = Ident("procedures");
    let mock = ts.call(ts.name(mocking), [ts.name(procedures)]);
    let body = [
        ts.import([ts.specifier(mocking.0, mocking)], package),
        ts.import([ts.namespace_import(procedures)], &format!("../{SCRIPT_FILE}")),
        export_replies(ts, package),
        ts.export(SPAN, ts.constant(Ident("mock"), mock)),
    ];
    let program = ts.program(SourceType::mjs(), Comments::default(), body);
    File::Script(Codegen::new().build(&program).code)
}

/// `export declare const mock: Mock<typeof procedures>;`
pub(super) fn mock_file(package: &str) -> File {
    let allocator = Allocator::default();
    let printer = Printer::new(&allocator);
    let ts = printer.ts;
    let interface = Ident("Mock");
    let procedures = Ident("procedures");
    let imports = [
        ts.import_type([ts.specifier(interface.0, interface)], package),
        ts.import_type([ts.namespace_import(procedures)], &format!("../{SCRIPT_FILE}")),
    ];
    let mock = ts.reference(interface, [ts.type_query(procedures)]);
    let body = vec![
        export_replies(ts, package),
        ts.export(SPAN, ts.declare_constant(Ident("mock"), mock)),
    ];

    declarations_file(printer, imports, body)
}

/// `export { err, ok, panic } from "@taba-build/rpc/vitest";`
fn export_replies<'a>(ts: Ts<'a>, package: &str) -> Statement<'a> {
    ts.export_from(["err", "ok", "panic"].map(|name| (Ident(name), name)), package)
}
