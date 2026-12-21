//! Core evaluation, control flow, conditions, restarts, environments, and call inspection.

use super::super::arithmetic;
use super::super::conditions::{
    find_restart_primitive, invoke_restart_primitive, restart_field_string, stopifnot_primitive,
    with_calling_handlers_primitive, with_restarts_primitive,
};
use super::super::environment::{
    assign_primitive, bind_list_to_env, find_primitive, parent_env_set, search_path_names,
};
use super::super::evaluation::{
    alist_primitive, assign_form, function_form, gc_primitive, loop_jump_or_site_error,
    matchcall_primitive, parse_primitive, return_form, substitute_primitive, switch_primitive,
    trycatch_primitive,
};
use super::super::registry::{gnu_internal_only_primitive, primitive_id_for_name};
use super::super::{
    check_primitive_arg_names, coercion, conditions, environment, evaluation, options, types,
};
use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{
    EvalError, EvalResult, RSignal, brace_form, eval, for_form, force_if_promise, if_form,
    repeat_form, while_form,
};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, raw_args, string_operand};
use r_core::primitive_ids::{
    ALIST, ARGS, AS_CALL, AS_ENVIRONMENT, AS_NAME, AS_PAIRLIST, ASSIGN, ASSIGN_FN, ATTACH, BASEENV,
    BINDING_IS_ACTIVE, BINDING_IS_LOCKED, BODY_FN, BRACE, BREAK, BROWSER_FN, CALL_FN,
    COMPUTE_RESTARTS, CONDITION_CALL, CONDITION_MESSAGE, CSTACK_INFO, DECLARE, DETACH, DFLTSTOP,
    DO_CALL, DOTS_ELT, DOTS_LENGTH, DOTS_NAMES, EMPTYENV, ENV_IS_LOCKED, ENV2LIST, ENVIRONMENT,
    ENVIRONMENT_ASSIGN, ENVIRONMENT_NAME, EVAL_FN, EXEC, EXISTS, EXPRESSION_FN, FIND_FN,
    FIND_RESTART, FOR, FORCEANDCALL, FORMALS, FUNCTION, GC_FN, GC_TIME, GCINFO, GCTORTURE,
    GCTORTURE2, GET, GETERRMESSAGE, GLOBALENV, IDENTITY_FN, IF, INTERRUPTS_SUSPENDED, INVISIBLE,
    INVOKE_RESTART, IS_RESTART, LAZYLOADDBFETCH, LIST2ENV, LOCAL_FN, LOCK_BINDING,
    LOCK_ENVIRONMENT, LS, MAKE_ACTIVE_BINDING, MATCHCALL, MEMORY_PROFILE, MESSAGE_FN, MISSING_FN,
    NARGS, NEW_ENV, NEXT, ON_EXIT, PAIRLIST_CTOR, PAREN, PARENT_ENV, PARENT_ENV_SET, PARENT_FRAME,
    PARSE_FN, POS_TO_ENV, PRIMITIVE_FN, PRIMTRACE, PRIMUNTRACE, PRINT_DEFERRED_WARNINGS,
    PrimitiveId, QUOTE, REG_FINALIZER, REPEAT, RESTART_DESCRIPTION, RETURN, RM, SEARCH_FN,
    SEARCHPATHS, SETERRMESSAGE, STOP, STOPIFNOT, SUBSTITUTE_FN, SUPERASSIGN, SUPPRESS_MESSAGES,
    SUPPRESS_WARNINGS, SWITCH, SYS_CALL, SYS_FRAME, SYS_FUNCTION, SYS_NFRAME, SYS_PARENT, TAILCALL,
    TILDE, TRY_INVOKE_RESTART, TRYCATCH, UNLOCK_BINDING, WARNING, WHILE, WITH_CALLING_HANDLERS,
    WITH_RESTARTS, WITHVISIBLE,
};

pub(super) fn dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> Option<EvalResult> {
    let mut handled = true;
    let result = dispatch_impl(heap, interner, id, args, caller_env, &mut handled);
    handled.then_some(result)
}

fn dispatch_impl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
    handled: &mut bool,
) -> EvalResult {
    match id {
        IF => if_form(heap, interner, args, caller_env),
        BRACE => brace_form(heap, interner, args, caller_env),
        ASSIGN => assign_form(heap, interner, args, caller_env, false),
        SUPERASSIGN => assign_form(heap, interner, args, caller_env, true),
        RETURN => return_form(heap, interner, args, caller_env),
        WHILE => while_form(heap, interner, args, caller_env),
        REPEAT => repeat_form(heap, interner, args, caller_env),
        FOR => for_form(heap, interner, args, caller_env),
        BREAK => loop_jump_or_site_error(heap, caller_env, true),
        NEXT => loop_jump_or_site_error(heap, caller_env, false),
        FUNCTION => function_form(heap, interner, args, caller_env),
        // Grouping evaluates once without demanding dense vector storage.
        PAREN => types::metadata_operand(heap, interner, args, caller_env),
        IDENTITY_FN => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            Ok(operands[0])
        }
        DFLTSTOP => {
            // GNU's do_dfltStop exactly: the carried message signals with
            // the carried call — NULL settling the call-less rendering
            // exactly as errorcall_dflt arranges. The message rides the
            // errbuf byte-exactly, invalid UTF-8 included.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            let bytes = match heap.object(operands[0]) {
                Some(RObject::String(vals)) if !vals.is_empty() => heap
                    .io
                    .native_encoding
                    .printf_prefix(interner.string_bytes(vals[0]), 8192)
                    .to_vec(),
                _ => Vec::new(),
            };
            heap.retain_error_message(&bytes)?;
            let carried = operands[1];
            let bare = carried == ValueId::NIL
                || matches!(heap.object(carried), Some(RObject::Nil) | None);
            heap.conditions.error_call = if bare { ValueId::NO_CALL } else { carried };
            if r_core::apply::has_condition_handlers(heap) {
                let condition = r_core::apply::make_condition_bytes(
                    heap,
                    interner,
                    &bytes,
                    if bare { ValueId::NIL } else { carried },
                    &["simpleError", "error", "condition"],
                    None,
                )?;
                r_core::apply::signal_condition(heap, interner, condition, caller_env)?;
                heap.conditions.error_signaled = true;
            }
            Err(match String::from_utf8(bytes) {
                Ok(text) => EvalError::Condition(text),
                Err(error) => EvalError::ByteCondition(error.into_bytes()),
            }
            .into())
        }
        STOP => conditions::stop_builtin(heap, interner, args, caller_env, false),
        NEW_ENV => environment::new_env_builtin(heap, interner, args, caller_env),
        EXISTS => environment::lookup_variable(
            heap,
            interner,
            args,
            caller_env,
            environment::Lookup::Exists,
        ),
        LS => environment::ls_builtin(heap, interner, args, caller_env),
        INVISIBLE => {
            // GNU's default exactly: the bare invisible() call hides NULL —
            // the argument is optional with NULL as its value.
            let first = raw_args(heap, args).first().copied();
            let operand = match first {
                Some(car) => {
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    force_if_promise(heap, interner, evaluated)?
                }
                None => ValueId::NIL,
            };
            // Visibility metadata is a print-system concern outside the slice;
            // the value passes through exactly as GNU's return shape.
            Ok(operand)
        }
        TRYCATCH => trycatch_primitive(heap, interner, args, caller_env),
        ASSIGN_FN => assign_primitive(heap, interner, args, caller_env),
        GET => {
            environment::lookup_variable(heap, interner, args, caller_env, environment::Lookup::Get)
        }
        SUPPRESS_WARNINGS => {
            conditions::suppress_warnings_builtin(heap, interner, args, caller_env)
        }
        PRIMITIVE_FN => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let name = string_operand(heap, interner, operands[0])
                .ok_or(EvalError::TypeError(".Primitive requires a name"))?;
            let internal_only = gnu_internal_only_primitive(&name);
            match primitive_id_for_name(&name) {
                Some(id) if !internal_only => Ok(heap.alloc(RObject::Primitive(id))),
                _ => Err(EvalError::TypeError("no such primitive function").into()),
            }
        }
        WARNING => conditions::warning_builtin(heap, interner, args, caller_env),
        MESSAGE_FN => conditions::message_builtin(heap, interner, args, caller_env),
        MISSING_FN => evaluation::missing_builtin(heap, interner, args, caller_env),
        PARENT_ENV => environment::parent_env_builtin(heap, interner, args, caller_env),
        REG_FINALIZER => environment::reg_finalizer_builtin(heap, interner, args, caller_env),
        PARENT_ENV_SET => parent_env_set(heap, interner, args, caller_env),
        EMPTYENV => Ok(ValueId::EMPTY_ENV),
        STOPIFNOT => stopifnot_primitive(heap, interner, args, caller_env),
        WITHVISIBLE => evaluation::withvisible_builtin(heap, interner, args, caller_env),
        AS_ENVIRONMENT => environment::as_environment_builtin(heap, interner, args, caller_env),
        AS_CALL => evaluation::as_call_builtin(heap, interner, args, caller_env),
        SEARCH_FN => {
            // The search path walks the enclosure chain dynamically —
            // user environment first, attached environments by their
            // name attribute, base last exactly as GNU.
            let genv = {
                let sym = interner.intern_symbol(".GlobalEnv");
                match r_core::env::lookup(heap, caller_env, sym) {
                    Some((_, binding)) => binding.value,
                    None => caller_env,
                }
            };
            let names = search_path_names(heap, interner, genv);
            let interned: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
            Ok(heap.alloc(RObject::String(interned)))
        }
        ATTACH => environment::attach_builtin(heap, interner, args, caller_env),
        DETACH => environment::detach_builtin(heap, interner, args, caller_env),
        POS_TO_ENV => environment::pos_to_env_builtin(heap, interner, args, caller_env),
        GC_TIME => {
            let (_, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
            check_primitive_arg_names(heap, interner, id, args)?;
            heap.arena.gc_timing = match first {
                None => true,
                Some(on) => types::timing_flag(heap, interner, on)?,
            };
            // The portable clock measures elapsed time only. Until the first
            // timed collection the cumulative totals are all exactly zero.
            let mut times = vec![0.0; 5];
            if heap.arena.gc_timed_collections != 0 {
                times.fill(f64::from_bits(r_core::object::NA_REAL_BITS));
                times[2] = heap.arena.gc_elapsed.as_secs_f64();
            }
            Ok(heap.alloc(RObject::Real(times)))
        }
        CALL_FN => evaluation::call_builtin(heap, interner, args, caller_env),
        DOTS_LENGTH | DOTS_NAMES | DOTS_ELT => {
            evaluation::dots_length_builtin(heap, interner, id, args, caller_env)
        }
        GCINFO => {
            // Returns the PRIOR state exactly as GNU; NA leaves the state
            // untouched, logical values set it. The missing-argument
            // surface answers GNU's closure-style phrasing exactly.
            if args == ValueId::NIL || matches!(heap.object(args), Some(RObject::Nil) | None) {
                return Err(EvalError::TypeError(
                    "argument \"verbose\" is missing, with no default",
                )
                .into());
            }
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let prior = heap.arena.gcinfo_state;
            if let Some(RObject::Logical(vals)) = heap.object(operands[0]) {
                match vals.first().copied().unwrap_or(r_core::object::NA_INTEGER) {
                    r_core::object::NA_INTEGER => {}
                    v => heap.arena.gcinfo_state = v != 0,
                }
            }
            Ok(heap.alloc(RObject::Logical(vec![prior as i32])))
        }
        ENV_IS_LOCKED => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let locked = r_core::env::is_locked(heap, operands[0]);
            Ok(heap.alloc(RObject::Logical(vec![locked as i32])))
        }
        BINDING_IS_LOCKED | BINDING_IS_ACTIVE | PrimitiveId::ACTIVE_BINDING_FUNCTION => {
            environment::binding_query(heap, interner, id, args, caller_env)
        }
        LOCK_BINDING | UNLOCK_BINDING => {
            environment::lock_binding_builtin(heap, interner, id, args, caller_env)
        }
        LOCK_ENVIRONMENT => environment::lock_environment_builtin(heap, interner, args, caller_env),
        MAKE_ACTIVE_BINDING => {
            environment::make_active_binding_builtin(heap, interner, args, caller_env)
        }
        PAIRLIST_CTOR => evaluation::pairlist_ctor_builtin(heap, interner, args, caller_env),
        AS_PAIRLIST => evaluation::as_pairlist_builtin(heap, interner, args, caller_env),
        ON_EXIT => evaluation::on_exit_builtin(heap, interner, args, caller_env),
        PrimitiveId::REFCNT => {
            evaluation::identity_builtin(heap, interner, args, caller_env, "refcnt")
        }
        PrimitiveId::ADDRESS => {
            evaluation::identity_builtin(heap, interner, args, caller_env, "address")
        }
        PrimitiveId::NAMED => {
            evaluation::identity_builtin(heap, interner, args, caller_env, "named")
        }
        PrimitiveId::INSPECT => evaluation::inspect_builtin(heap, interner, args, caller_env),
        PrimitiveId::RETURN_VALUE => {
            evaluation::return_value_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::SYS_ON_EXIT => {
            evaluation::sys_on_exit_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::TRACEBACK_INTERNAL => {
            evaluation::traceback_internal_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::ADD_TASK_CALLBACK => {
            evaluation::add_task_callback_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::REMOVE_TASK_CALLBACK => {
            evaluation::remove_task_callback_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::GET_TASK_CALLBACK_NAMES => {
            evaluation::get_task_callback_names_builtin(heap, interner, args, caller_env)
        }
        NARGS => {
            // GNU's do_nargs exactly — walk the context stack for the
            // innermost closure activation whose frame IS the calling
            // environment: a nargs() promise forced inside another
            // closure's evaluation still answers the count of the frame
            // it lexically belongs to, NA outside any closure.
            let n = heap
                .eval
                .contexts
                .iter()
                .rev()
                .find(|c| c.frame == caller_env)
                .map(|c| c.nargs as i32)
                .unwrap_or(r_core::object::NA_INTEGER);
            Ok(heap.alloc(RObject::Integer(vec![n])))
        }
        SYS_NFRAME | SYS_PARENT | SYS_FRAME | SYS_CALL | SYS_FUNCTION => {
            evaluation::sys_context_builtin(heap, interner, id, args, caller_env)
        }
        MATCHCALL => matchcall_primitive(heap, interner, args, caller_env),
        AS_NAME => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            coercion::coerce_symbol(heap, interner, operands[0], caller_env)
        }
        PARENT_FRAME => evaluation::parent_frame_builtin(heap, interner, args, caller_env),
        LIST2ENV => {
            // GNU's do_list2env exactly — list2env(x, envir) positional:
            // the closure arranges the fresh environment when envir is
            // NULL, so the internal demands an environment exactly as
            // GNU's "'envir' argument must be an environment" and copies
            // the fully-named list elementwise into it.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            if !matches!(heap.object(operands[1]), Some(RObject::Environment { .. })) {
                return Err(EvalError::Condition(
                    "'envir' argument must be an environment".to_string(),
                )
                .into());
            }
            bind_list_to_env(heap, interner, operands[0], operands[1])
        }
        MEMORY_PROFILE => options::memory_profile_builtin(heap, interner),
        CSTACK_INFO => evaluation::cstack_info_builtin(heap, interner, args, caller_env),
        GCTORTURE | GCTORTURE2 => {
            options::gctorture_builtin(heap, interner, args, caller_env, id == GCTORTURE2)
        }
        ENVIRONMENT_ASSIGN => {
            environment::environment_assign_builtin(heap, interner, args, caller_env)
        }
        FORCEANDCALL => evaluation::forceandcall_builtin(heap, interner, args, caller_env),
        DECLARE | PRIMTRACE | PRIMUNTRACE => Ok(ValueId::NIL),
        DO_CALL => evaluation::do_call_builtin(heap, interner, args, caller_env),
        BROWSER_FN => {
            // Headless browser(): validate formal argument names like GNU's
            // do_browser matchArgs, honor `expr = FALSE`, and enforce
            // `_R_CHECK_BROWSER_NONINTERACTIVE_` in non-interactive sessions.
            let matched = r_core::prim::match_raw_args_with_warnings(
                heap,
                interner,
                args,
                caller_env,
                &["text", "condition", "expr", "skipCalls"],
            )?;
            let should_browse = if let Some(expr_arg) = matched[2] {
                let expr_val = eval(heap, interner, expr_arg, caller_env)?;
                let bools = arithmetic::logicals_of_value(heap, expr_val).map_err(RSignal::from)?;
                bools.first().copied() != Some(0)
            } else {
                true
            };
            if should_browse && !heap.io.interactive {
                let trap = heap
                    .io
                    .environment_value("_R_CHECK_BROWSER_NONINTERACTIVE_")
                    .is_some_and(|val| {
                        matches!(
                            val.as_str(),
                            "T" | "True" | "TRUE" | "true" | "1" | "yes" | "YES" | "Yes"
                        )
                    });
                if trap {
                    return Err(EvalError::Condition(
                        "non-interactive browser() -- left over from debugging?".to_owned(),
                    )
                    .into());
                }
            }
            heap.eval.visible = false;
            Ok(ValueId::NIL)
        }
        ENV2LIST => environment::env2list_builtin(heap, interner, args, caller_env),
        BODY_FN => evaluation::body_builtin(heap, interner, args, caller_env),
        FIND_FN => find_primitive(heap, interner, args, caller_env),
        GETERRMESSAGE => {
            let text = interner
                .intern_bytes_marked(heap.error_message_bytes(), r_core::intern::EncMark::Unknown);
            Ok(heap.alloc(RObject::String(vec![text])))
        }
        SETERRMESSAGE => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let Some(RObject::String(text)) = heap.object(operands[0]) else {
                return Err(
                    EvalError::TypeError("error message must be a character string").into(),
                );
            };
            let [text] = text.as_slice() else {
                return Err(
                    EvalError::TypeError("error message must be a character string").into(),
                );
            };
            let bytes = interner.string_bytes(*text);
            r_core::apply::set_error_message_bytes(
                heap,
                if bytes == b"\0NA" { b"NA" } else { bytes },
            )?;
            Ok(ValueId::NIL)
        }
        INTERRUPTS_SUSPENDED => {
            // Non-interactive sessions never suspend interrupts — GNU's
            // oracle pins FALSE regardless of the setting argument.
            Ok(heap.alloc(RObject::Logical(vec![0])))
        }
        PRINT_DEFERRED_WARNINGS => {
            // GNU's R_PrintDeferredWarnings exactly: pending warnings drain
            // under the `In addition: ` header the moment try() renders its
            // caught error, exactly as errors.c arranges.
            if !heap.conditions.pending_warnings.is_empty() {
                let pending = std::mem::take(&mut heap.conditions.pending_warnings);
                crate::session::save_last_warning(heap, interner, &pending);
                let block = format!(
                    "In addition: {}",
                    crate::session::format_warning_block(&pending, heap.warning_limit())
                );
                heap.io.emit_message(&block);
            }
            Ok(ValueId::NIL)
        }
        RM => environment::rm_builtin(heap, interner, args, caller_env),
        GLOBALENV => Ok(heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV)),
        BASEENV => Ok(heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV)),
        ENVIRONMENT_NAME => environment::environment_name_builtin(heap, interner, args, caller_env),
        ENVIRONMENT => environment::environment_builtin(heap, interner, args, caller_env),
        QUOTE => evaluation::quote_builtin(heap, interner, args),
        TILDE => evaluation::tilde_builtin(heap, interner, args, caller_env),
        WITH_RESTARTS => with_restarts_primitive(heap, interner, args, caller_env),
        INVOKE_RESTART => invoke_restart_primitive(heap, interner, args, caller_env, false),
        TRY_INVOKE_RESTART => invoke_restart_primitive(heap, interner, args, caller_env, true),
        FIND_RESTART => find_restart_primitive(heap, interner, args, caller_env),
        COMPUTE_RESTARTS => {
            let mut objects: Vec<ValueId> = heap
                .conditions
                .restart_stack
                .iter()
                .rev()
                .map(|entry| entry.object)
                .collect();
            objects.push(conditions::abort_restart(heap, interner)?);
            Ok(heap.alloc(RObject::List(objects)))
        }
        IS_RESTART => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let inherits_restart = get_attrib(heap, interner, operands[0], "class")
                .map(|c| string_vec(heap, interner, c).iter().any(|s| s == "restart"))
                .unwrap_or(false);
            Ok(heap.alloc(RObject::Logical(vec![if inherits_restart { 1 } else { 0 }])))
        }
        RESTART_DESCRIPTION => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let Some(text) = restart_field_string(heap, interner, operands[0], "description")
            else {
                return Ok(ValueId::NIL);
            };
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
        }
        WITH_CALLING_HANDLERS => with_calling_handlers_primitive(heap, interner, args, caller_env),
        GC_FN => gc_primitive(heap, interner, args, caller_env),
        ALIST => alist_primitive(heap, interner, args, caller_env),
        SWITCH => switch_primitive(heap, interner, args, caller_env),
        SUPPRESS_MESSAGES => {
            // Suppression is a depth counter on the heap — message() reads
            // it at emission time exactly as GNU's diversion check.
            // Suppression is a depth counter on the heap.
            heap.conditions.message_suppressed += 1;
            let operands = eval_args(heap, interner, args, caller_env, 1);
            heap.conditions.message_suppressed -= 1;
            operands.map(|v| v[0])
        }
        SEARCHPATHS => {
            let genv = {
                let sym = interner.intern_symbol(".GlobalEnv");
                match r_core::env::lookup(heap, caller_env, sym) {
                    Some((_, binding)) => binding.value,
                    None => caller_env,
                }
            };
            let names = search_path_names(heap, interner, genv);
            let interned: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
            Ok(heap.alloc(RObject::String(interned)))
        }
        EXPRESSION_FN => evaluation::expression_builtin(heap, interner, args),
        PARSE_FN => parse_primitive(heap, interner, args, caller_env),
        CONDITION_CALL => {
            // conditionCall reads the call slot of the condition exactly
            // as GNU — the second element of the named-list shape the
            // runtime constructs, NULL when the error carried no call.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            match heap.object(operands[0]) {
                Some(RObject::List(items)) if items.len() >= 2 => Ok(items[1]),
                _ => Ok(ValueId::NIL),
            }
        }
        LOCAL_FN => r_core::apply::local_form(heap, interner, args, caller_env),
        EVAL_FN => evaluation::eval_builtin(heap, interner, args, caller_env),
        EXEC => evaluation::exec_builtin(heap, interner, args, caller_env),
        TAILCALL => evaluation::tailcall_builtin(heap, interner, args, caller_env),
        LAZYLOADDBFETCH => evaluation::lazyloaddbfetch_builtin(heap, interner, args, caller_env),
        SUBSTITUTE_FN => substitute_primitive(heap, interner, args, caller_env),
        ARGS => evaluation::args_builtin(heap, interner, args, caller_env),
        FORMALS => evaluation::formals_builtin(heap, interner, args, caller_env),
        CONDITION_MESSAGE => {
            conditions::condition_message_builtin(heap, interner, args, caller_env)
        }
        _ => {
            *handled = false;
            Ok(ValueId::NIL)
        }
    }
}
