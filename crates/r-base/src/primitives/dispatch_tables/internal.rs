//! `.Internal(...)` dispatch table with exhaustive `DirectInternal` routing.

use super::super::connections::read_dcf_primitive;
use super::super::linalg::{
    la_dgecon_internal, la_dtrcon_internal, la_zgecon_internal, la_ztrcon_internal,
};
use super::super::registry::{DirectInternal, primitive_id_for_name};
use super::super::strings::gnu_boolean_scalar;
use super::super::{
    allnames, bits, bytecode, call_primitive, cholesky, coercion, conditions, connections,
    dataframe, environment, evaluation, packages, printing, registry, s4, sampling, serialization,
    splice_internal_dots, strtrim, system, vectors,
};
use super::internal_ops;
use r_core::eval::{EvalError, EvalResult, eval};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, raw_args};
use r_core::primitive_ids::{CBIND, IS_LOADED, IS_PRIMITIVE, IS_UNSORTED, IS_VECTOR, RBIND};

pub(super) fn call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's .Internal evaluates its single argument as a direct
    // internal call — in the new world the inner call evaluates
    // exactly as written, the internal table being the primitives.
    // Unknown inner function heads raise GNU's exact no-internal-
    // function error rather than the unbound-variable fallback.
    let raw = raw_args(heap, args);
    match raw.first() {
        Some(expr) => {
            if let Some(RObject::Language { car, cdr, .. }) = heap.object(*expr) {
                let inner_args = *cdr;
                if let Some(RObject::Symbol { name, .. }) = heap.object(*car) {
                    let head = interner.symbol_name(*name).to_string();
                    match registry::direct_internal(&head) {
                        Some(DirectInternal::Quit) => {
                            return system::quit_builtin(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::SetFileTime) => {
                            return system::set_file_time(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::CommandArgs) => {
                            return internal_ops::command_args(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::GetLoadedDlls) => {
                            return crate::packages::lookup::loaded(heap, interner);
                        }
                        Some(DirectInternal::GetSymbolInfo) => {
                            return internal_ops::get_symbol_info(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::GetRegisteredRoutines) => {
                            let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
                            return crate::packages::lookup::routines(heap, interner, ops[0]);
                        }
                        Some(DirectInternal::Recall) => {
                            return evaluation::recall_builtin(heap, interner, caller_env);
                        }
                        Some(DirectInternal::Bind) => {
                            let op = if head == "cbind" { CBIND } else { RBIND };
                            return dataframe::bind_internal(
                                heap, interner, op, *expr, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::AsCharacterFactor) => {
                            return coercion::as_character_factor_internal(
                                heap, interner, *expr, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ReadDcf) => {
                            return read_dcf_primitive(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::GetNamespaceValue) => {
                            return internal_ops::get_namespace_value(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::SetS4Object) => {
                            return s4::set_s4_object(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::Stop) => {
                            return conditions::stop_builtin(
                                heap, interner, inner_args, caller_env, true,
                            );
                        }
                        Some(DirectInternal::SignalCondition) => {
                            let values = eval_args(heap, interner, inner_args, caller_env, 3)?;
                            r_core::apply::signal_condition(heap, interner, values[0], caller_env)?;
                            heap.eval.visible = true;
                            return Ok(ValueId::NIL);
                        }
                        Some(DirectInternal::AddCondHands) => {
                            return conditions::add_calling_handlers(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::RportGlobalHandlers) => {
                            let list = eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                            return conditions::global_handlers(heap, interner, list, caller_env);
                        }
                        Some(DirectInternal::ObjectInfo) => {
                            return evaluation::identity_builtin(
                                heap, interner, inner_args, caller_env, &head,
                            );
                        }
                        Some(DirectInternal::SysCalls) => {
                            return Ok(evaluation::sys_stack(heap, caller_env, false));
                        }
                        Some(DirectInternal::SysFrames) => {
                            return Ok(evaluation::sys_stack(heap, caller_env, true));
                        }
                        Some(DirectInternal::SysParents) => {
                            return Ok(evaluation::sys_parents(heap, caller_env));
                        }
                        Some(DirectInternal::SysSleep) => {
                            return system::sys_sleep_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::SysGlob) => {
                            return system::sys_glob_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::Readline) => {
                            return system::readline_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::Isatty) => {
                            return connections::isatty_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::IsIncomplete) => {
                            return connections::is_incomplete_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::Truncate) => {
                            return connections::truncate_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ReadRenviron) => {
                            return system::read_renviron_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ImportIntoEnv) => {
                            return environment::import_into_env_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::LaVersion) => {
                            let s = interner.intern_string("3.12.0");
                            return Ok(heap.alloc(RObject::String(vec![s])));
                        }
                        Some(DirectInternal::CompilerVersion) => {
                            let s = interner.intern_string("rustc (pure Rust)");
                            return Ok(heap.alloc(RObject::String(vec![s])));
                        }
                        Some(DirectInternal::SetTimeLimit) => {
                            return system::set_time_limit_internal(
                                heap, interner, inner_args, caller_env, 3,
                            );
                        }
                        Some(DirectInternal::SetSessionTimeLimit) => {
                            return system::set_time_limit_internal(
                                heap, interner, inner_args, caller_env, 2,
                            );
                        }
                        Some(DirectInternal::MemMaxNSize) => {
                            return system::mem_max_size_internal(
                                heap, interner, inner_args, caller_env, true,
                            );
                        }
                        Some(DirectInternal::MemMaxVSize) => {
                            return system::mem_max_size_internal(
                                heap, interner, inner_args, caller_env, false,
                            );
                        }
                        Some(DirectInternal::IcuGetCollate) => {
                            let _ = eval_args(heap, interner, inner_args, caller_env, 1)?;
                            let s = interner.intern_string("ICU not in use");
                            return Ok(heap.alloc(RObject::String(vec![s])));
                        }
                        Some(DirectInternal::IcuSetCollate) => {
                            heap.eval.visible = false;
                            return Ok(ValueId::NIL);
                        }
                        Some(
                            DirectInternal::BrowserText
                            | DirectInternal::BrowserCondition
                            | DirectInternal::BrowserSetDebug,
                        ) => {
                            let _ = eval_args(heap, interner, inner_args, caller_env, 1)?;
                            return Err(EvalError::Condition(
                                "no browser context to query".to_string(),
                            )
                            .into());
                        }
                        Some(DirectInternal::DebugOnOff) => {
                            return system::debug_on_off_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::CurlVersion) => {
                            let s = interner.intern_string("");
                            return Ok(heap.alloc(RObject::String(vec![s])));
                        }
                        Some(DirectInternal::Unz) => {
                            return connections::unz_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::RportDetectCores) => {
                            return system::detect_cores_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::RportNextRngStream) => {
                            return system::next_rng_stream_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::GetBindingType) => {
                            return evaluation::get_binding_type_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DelayedBindingExpression) => {
                            return evaluation::delayed_binding_expr_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DelayedBindingEnvironment) => {
                            return evaluation::delayed_binding_env_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ForcedBindingExpression) => {
                            return evaluation::forced_binding_expr_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::GetDotType) => {
                            return evaluation::get_dot_type_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DotDelayedExpression) => {
                            return evaluation::dot_delayed_expr_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DotDelayedEnvironment) => {
                            return evaluation::dot_delayed_env_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DotForcedExpression) => {
                            return evaluation::dot_forced_expr_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DotsExist) => {
                            return evaluation::dots_exist_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DotsLength) => {
                            return evaluation::dots_length_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DotsNames) => {
                            return evaluation::dots_names_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DotsElt) => {
                            return evaluation::dots_elt_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ObjSxp) => {
                            let obj = heap.alloc(RObject::S4Object);
                            return Ok(obj);
                        }
                        Some(DirectInternal::Open) => {
                            return connections::open_connection_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::PushBack) => {
                            return connections::push_back_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ClearPushBack) => {
                            return connections::clear_push_back_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::TextConnection) => {
                            return connections::text_connection(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::TextConnectionValue) => {
                            let con = eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                            return Ok(connections::text_connection_value(
                                heap, interner, con, false,
                            )?);
                        }
                        Some(DirectInternal::OneSampleT) => {
                            return super::super::stats_native::one_sample_t(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::InterpolationKnots) => {
                            return super::super::stats_native::interpolation_knots(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::VectorEnd) => {
                            return vectors::vector_end(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::FilterRows) => {
                            return dataframe::filter_rows(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::CopyDfAttr) => {
                            return dataframe::copy_df_attr(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::ShortRowNames) => {
                            return internal_ops::short_row_names(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::Prmatrix) => {
                            return printing::prmatrix(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::RportMethodsDispatch) => {
                            let value = eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                            let prior = !heap.eval.methods_dispatch_disabled;
                            if value != ValueId::NIL {
                                heap.eval.methods_dispatch_disabled =
                                    !gnu_boolean_scalar(heap, interner, value)?;
                            }
                            return Ok(heap.alloc(RObject::Logical(vec![i32::from(prior)])));
                        }
                        Some(DirectInternal::AsFunctionDefault) => {
                            return evaluation::as_function_default(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::BitConversion) => {
                            return bits::convert(heap, interner, &head, inner_args, caller_env);
                        }
                        Some(DirectInternal::RportGlibcTime) => {
                            return Ok(heap.alloc(RObject::Logical(vec![i32::from(cfg!(all(
                                target_os = "linux",
                                target_env = "gnu"
                            )))])));
                        }
                        Some(DirectInternal::RportTimezoneName) => {
                            let name = system::system_timezone_name(heap);
                            let name = interner.intern_string(name.as_deref().unwrap_or("\0NA"));
                            return Ok(heap.alloc(RObject::String(vec![name])));
                        }
                        Some(DirectInternal::RportCanUnloadNamespace) => {
                            return internal_ops::rport_can_unload_namespace(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::UnregisterNamespace) => {
                            return packages::unregister_namespace(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::GetRegisteredNamespace) => {
                            return internal_ops::get_registered_namespace(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::Get0) => {
                            return environment::lookup_variable(
                                heap,
                                interner,
                                inner_args,
                                caller_env,
                                environment::Lookup::Get0,
                            );
                        }
                        Some(DirectInternal::IsNamespaceEnv) => {
                            let ns = eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                            let result = packages::is_namespace(heap, interner, ns)?;
                            return Ok(heap.alloc(RObject::Logical(vec![i32::from(result)])));
                        }
                        Some(DirectInternal::Topenv) => {
                            return packages::topenv(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::RportNamespaceExportsEnv) => {
                            return packages::namespace_exports_env(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::BodyCode) => {
                            return bytecode::body_code_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::Disassemble) => {
                            return bytecode::disassemble_internal(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::CompilerLoad) => {
                            return serialization::compiler_load(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::CompilerSave) => {
                            return serialization::compiler_save(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::BcVersion) => {
                            eval_args(heap, interner, inner_args, caller_env, 0)?;
                            return Ok(
                                heap.alloc(RObject::Integer(vec![r_core::gnuser::GNU_BC_VERSION]))
                            );
                        }
                        Some(DirectInternal::Compiler) => {
                            return internal_ops::compiler(
                                heap, interner, &head, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::AllNames) => {
                            return allnames::internal(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::Strtrim) => {
                            return strtrim::internal(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::RportEncodeStringFields) => {
                            return printing::encode_string_fields(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::AdditiveTerms) => {
                            return super::super::model::additive_terms(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::FrameFromColumns) => {
                            return super::super::model::frame_from_columns(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ModelVariableNames) => {
                            return super::super::model::variable_names(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::ModelFrameClasses) => {
                            return super::super::model::frame_classes(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DecimalRecords) => {
                            return super::super::connections::scan::decimal_records(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DecimalIntegers) => {
                            return super::super::connections::scan::decimal_integers(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::NumericResponse) => {
                            return super::super::model::numeric_response(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::LmResult) => {
                            return super::super::model::lm_result(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::GlmWorking) => {
                            return super::super::model::glm_working(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::NumericFrame) => {
                            return super::super::model::numeric_frame(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::PredictionDesign) => {
                            return super::super::model::prediction_design(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::AdditiveDesign) => {
                            return super::super::model::additive_design(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::RportGrid) => {
                            return r_graphics::grid_device(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::Lapack) => {
                            return cholesky::internal(
                                heap, interner, &head, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::LaDgecon) => {
                            return la_dgecon_internal(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::LaZgecon) => {
                            return la_zgecon_internal(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::LaDtrcon) => {
                            return la_dtrcon_internal(
                                heap, interner, inner_args, caller_env, false,
                            );
                        }
                        Some(DirectInternal::LaDtrcon3) => {
                            return la_dtrcon_internal(
                                heap, interner, inner_args, caller_env, true,
                            );
                        }
                        Some(DirectInternal::LaZtrcon) => {
                            return la_ztrcon_internal(
                                heap, interner, inner_args, caller_env, false,
                            );
                        }
                        Some(DirectInternal::LaZtrcon3) => {
                            return la_ztrcon_internal(
                                heap, interner, inner_args, caller_env, true,
                            );
                        }
                        Some(DirectInternal::Isdebugged) => {
                            let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
                            let marked = heap.eval.debugged.contains(&ops[0]);
                            return Ok(heap.alloc(RObject::Logical(vec![marked as i32])));
                        }
                        Some(DirectInternal::EnvProfile) => {
                            return internal_ops::env_profile(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::IsPrimitive) => {
                            return call_primitive(
                                heap,
                                interner,
                                IS_PRIMITIVE,
                                inner_args,
                                caller_env,
                            );
                        }
                        Some(DirectInternal::IsVector) => {
                            return call_primitive(
                                heap, interner, IS_VECTOR, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::IsUnsorted) => {
                            return call_primitive(
                                heap,
                                interner,
                                IS_UNSORTED,
                                inner_args,
                                caller_env,
                            );
                        }
                        Some(DirectInternal::IsLoaded) => {
                            return call_primitive(
                                heap, interner, IS_LOADED, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DebugMode) => {
                            return internal_ops::debug_mode(
                                heap, interner, &head, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::SerializeInfoFromConn) => {
                            return serialization::info_from_connection(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::DelayedAssign) => {
                            return internal_ops::delayed_assign(
                                heap, interner, inner_args, caller_env,
                            );
                        }
                        Some(DirectInternal::FileShow) => {
                            return internal_ops::file_show(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::Sample) => {
                            return sampling::sample(
                                heap,
                                interner,
                                inner_args,
                                caller_env,
                                head == "sample2",
                            );
                        }
                        Some(DirectInternal::Warning) => {
                            return internal_ops::warning(heap, interner, inner_args, caller_env);
                        }
                        Some(DirectInternal::DfltWarn) => {
                            return internal_ops::dflt_warn(heap, interner, inner_args, caller_env);
                        }
                        None => {}
                    }
                    if primitive_id_for_name(&head).is_none()
                        && !matches!(
                            head.as_str(),
                            "builtins"
                                | "eval"
                                | "substitute"
                                | "sys.calls"
                                | "sys.frames"
                                | "sys.function"
                                | "sys.parent"
                                | "browser"
                                | "traceback"
                                | "gc"
                                | "printDeferredWarnings"
                                | "delayedAssign"
                                | "radixsort"
                        )
                    {
                        // The unknown-internal error attributes to
                        // the .Internal invocation itself exactly
                        // as the oracle's `in .Internal(head())`
                        // arranges — the primitive frame skip for
                        // internal transparency must not swallow it.
                        if heap.conditions.error_call == ValueId::NIL {
                            heap.conditions.error_call = heap.eval.primitive_call;
                        }
                        return Err(EvalError::Condition(format!(
                            "there is no .Internal function '{head}'"
                        ))
                        .into());
                    }
                }
            }
            // GNU resolves the internal target through the table,
            // never the environment — user shadowing cannot reach
            // inside .Internal exactly as the funtab lookup arranges.
            // The raw inner pairlist passes through unevaluated,
            // exactly the contract every primitive already carries.
            if let Some(RObject::Language { car, cdr, .. }) = heap.object(*expr) {
                let inner_args = *cdr;
                if let Some(RObject::Symbol { name, .. }) = heap.object(*car) {
                    let head = interner.symbol_name(*name).to_string();
                    if let Some(id) = primitive_id_for_name(&head) {
                        let inner_args = if head == "NextMethod" {
                            // GNU do_nextmethod inspects the wrapper's literal `...`
                            // cell and reads the dots pairlist from the wrapper frame;
                            // ordinary .Internal forwarding must not splice it early.
                            inner_args
                        } else {
                            splice_internal_dots(heap, interner, inner_args, caller_env)
                        };
                        return call_primitive(heap, interner, id, inner_args, caller_env);
                    }
                }
            }
            eval(heap, interner, *expr, caller_env)
        }
        None => Ok(ValueId::NIL),
    }
}
