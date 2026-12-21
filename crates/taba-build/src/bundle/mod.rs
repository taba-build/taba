use std::{
    borrow::Cow,
    fmt, mem,
    path::Path,
    sync::{Arc, Mutex},
};

use build_intent::BuildContext;
pub use error::BundleError;
use taba_rolldown::{
    rolldown::{Bundler, BundlerOptions, CodeSplittingMode, InputItem, OutputFormat},
    rolldown_common::{AddonOutputOption, Output},
    rolldown_error::{BuildDiagnostic, EventKind},
    rolldown_plugin::{
        HookLoadArgs, HookLoadOutput, HookLoadReturn, HookUsage, Plugin, SharedLoadPluginContext,
    },
    rolldown_utils::stabilize_id::stabilize_id,
};

mod error;

/// Bundles `module` and its imports into one script.
///
/// Like any ES module, it runs in strict mode.
///
/// Reruns the build script when `module`, its imports, or their `tsconfig.json` change.
///
/// # Errors
///
/// When `module` isn't a UTF-8 path, the async runtime rolldown runs on can't start, or rolldown
/// fails or can't resolve an import.
pub fn bundle(module: impl AsRef<Path>) -> Result<String, BundleError> {
    bundle_path(module.as_ref())
}

fn bundle_path(module: &Path) -> Result<String, BundleError> {
    let import = module.to_str().ok_or_else(|| BundleError::not_utf8(module))?;
    let options = BundlerOptions {
        input: Some(vec![InputItem { name: None, import: import.to_owned() }]),
        format: Some(OutputFormat::Iife),
        code_splitting: Some(CodeSplittingMode::Bool(false)),
        // Rolldown's `strict` goes above the IIFE, but we need it inside to keep it in effect when
        // included as part of a larger script.
        intro: Some(AddonOutputOption::String(Some(r#""use strict";"#.to_owned()))),
        ..BundlerOptions::default()
    };
    let failed = |diagnostics| BundleError::bundle(module, diagnostics);
    let context = Arc::new(Mutex::new(BuildContext::new()));
    let load = Load { context: Arc::clone(&context) };

    let runtime =
        tokio::runtime::Builder::new_current_thread().build().map_err(BundleError::runtime)?;
    let mut bundler = Bundler::with_plugins(options, vec![Arc::new(load)])
        .map_err(|errors| failed(errors.into_vec()))?;
    let output =
        runtime.block_on(bundler.generate()).map_err(|errors| failed(errors.into_vec()))?;

    let changed = mem::take(&mut *context.lock().unwrap()).finish();
    if !changed.is_empty() {
        return Err(BundleError::changed(module, changed));
    }

    // rolldown leaves an import it can't resolve as a global.
    let unresolved: Vec<_> = output
        .warnings
        .into_iter()
        .filter(|warning| matches!(warning.kind(), EventKind::UnresolvedImport))
        .collect();
    if !unresolved.is_empty() {
        return Err(failed(unresolved));
    }
    // An empty chunk is a script that does nothing.
    let code = output.assets.into_iter().find_map(|asset| match asset {
        Output::Chunk(chunk) => Some(chunk.code.clone()),
        Output::Asset(_) => None,
    });
    Ok(code.unwrap_or_default())
}

/// Reads each module through [`BuildContext`], rerunning the build script when it changes.
#[derive(Debug)]
struct Load {
    context: Arc<Mutex<BuildContext>>,
}

impl Plugin for Load {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("taba:load")
    }

    async fn load(&self, ctx: SharedLoadPluginContext, args: &HookLoadArgs<'_>) -> HookLoadReturn {
        let path = Path::new(args.id);
        let unloadable = |reason: &dyn fmt::Display| {
            let id = stabilize_id(args.id, ctx.cwd());
            BuildDiagnostic::unloadable_dependency(id.into(), None, reason.to_string().into())
        };

        let mut context = self.context.lock().unwrap();
        let bytes = context.read(path).map_err(|error| unloadable(&error))?;
        let code = String::from_utf8(bytes).map_err(|error| unloadable(&error))?;
        // A module's `tsconfig.json` changes how rolldown compiles it.
        if let Some(tsconfig) = ctx.options().transform_options.discover_tsconfig_file(path) {
            context.declare(tsconfig);
        }

        Ok(Some(HookLoadOutput { code: code.into(), ..HookLoadOutput::default() }))
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::Load
    }
}
