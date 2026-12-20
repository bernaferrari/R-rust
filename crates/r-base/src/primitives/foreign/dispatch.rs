use super::archive::unzip_native_adapter;
use super::cluster_adapters::{
    hcass2_fortran_native_adapter, hclust_fortran_native_adapter, kmeans_simple_c_native_adapter,
    kmns_fortran_native_adapter, rcont2_c_native_adapter, renctest_c_native_adapter,
};
use super::countfields::countfields_native_adapter;
use super::marshal::{check_dotcode_buffers, strip_dotcode_controls};
use super::smooth::setppr_fortran_native_adapter;
use super::smooth::{
    kernsmooth_linbin, loess_c_native_adapter, loess_fortran_native_adapter,
    setsmu_fortran_native_adapter, smart_fortran_native_adapter, supsmu_fortran_native_adapter,
};
use super::ts_adapters::{
    holtwinters_c_native_adapter, integrate_dqagi_native_adapter, integrate_dqags_native_adapter,
    multi_burg_c_native_adapter, pppred_fortran_native_adapter, stl_fortran_native_adapter,
};
use super::utils_adapters::edit_native_adapter;
use super::*;

pub fn foreign_interface_stub(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    registration::invoke(
        heap,
        interner,
        primitive,
        args,
        caller_env,
        |heap, interner, args| {
            if primitive == DOT_CALL
                && let Some((address, data, _)) = pairlist_parts(heap, args)
                && let Some(registration) = native_registration_of(heap, address)
                && registration.package == "base"
            {
                // The checked symbol selected by registration::invoke owns
                // both the interface and arity. Pass only its actual arguments.
                let handler = match registration.symbol {
                    "R_addTaskCallback" => evaluation::add_task_callback_builtin,
                    "R_getTaskCallbackNames" => evaluation::get_task_callback_names_builtin,
                    "R_removeTaskCallback" => evaluation::remove_task_callback_builtin,
                    _ => return Err(EvalError::TypeError("unknown base callback").into()),
                };
                return handler(heap, interner, data, caller_env);
            }
            if matches!(primitive, DOT_CALL | EXTERNAL_GRAPHICS) {
                return super::super::call_primitive_cold(
                    heap, interner, primitive, args, caller_env,
                );
            }
            dispatch_foreign(heap, interner, args, caller_env, primitive)
        },
    )
}

fn dispatch_foreign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    if primitive == DOT_EXTERNAL {
        let operands = raw_args(heap, args);
        if !operands.is_empty() {
            let routine_value = eval(heap, interner, operands[0], caller_env)?;
            let routine = force_if_promise(heap, interner, routine_value)?;
            if let Some(registration) = native_registration_of(heap, routine) {
                if registration.package == "utils"
                    && matches!(registration.symbol, "Rprof" | "Rprofmem")
                {
                    // GNU's disabled do_Rprof and do_Rprofmem are registered
                    // routines. .External still evaluates the actuals first,
                    // without inspecting, materializing or opening a filename.
                    let roots = heap.eval.eval_roots.frame();
                    for (index, &expr) in operands.iter().enumerate().skip(1) {
                        if expr == ValueId::MISSING {
                            return Err(EvalError::Condition(format!(
                                "argument {} is empty",
                                index + 1
                            ))
                            .into());
                        }
                        let value = eval(heap, interner, expr, caller_env)?;
                        roots.protect(force_if_promise(heap, interner, value)?);
                    }
                    return Err(EvalError::TypeError(if registration.symbol == "Rprof" {
                        "R profiling is not available on this system"
                    } else {
                        "memory profiling is not available on this system"
                    })
                    .into());
                }
                // stats/src/complete_cases.c consumes the evaluated tail of
                // .External's pairlist. The shared implementation forces each
                // argument once, including promises cached by PACKAGE handling.
                if registration.package == "stats"
                    && registration.interface == "External"
                    && registration.symbol == "compcases"
                {
                    let (_, data, _) = pairlist_parts(heap, args)
                        .ok_or(EvalError::UnsupportedForm("wrong argument count"))?;
                    return dataframe::complete_cases_builtin(heap, interner, data, caller_env);
                }
                if registration.package == "stats"
                    && registration.interface == "External"
                    && matches!(registration.symbol, "doD" | "deriv")
                {
                    if operands.len() - 1 != registration.arity as usize {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            operands.len() - 1,
                            registration.arity as usize,
                        ));
                    }
                    let roots = heap.eval.eval_roots.frame();
                    roots.protect(args);
                    return stats_native::derivative_external(
                        heap,
                        interner,
                        &operands[1..],
                        caller_env,
                    );
                }
                if registration.package == "graphics"
                    && matches!(registration.symbol, "C_convertX" | "C_convertY")
                {
                    let (_, rest, _) = pairlist_parts(heap, args)
                        .ok_or(EvalError::UnsupportedForm("wrong argument count"))?;
                    return r_graphics::grconvert_external(
                        heap,
                        interner,
                        rest,
                        caller_env,
                        registration.symbol == "C_convertX",
                    );
                }
                if registration.package == "grDevices"
                    && registration.interface == "External"
                    && matches!(registration.symbol, "PDF" | "PostScript")
                {
                    let roots = heap.eval.eval_roots.frame();
                    roots.protect(args);
                    roots.protect(caller_env);
                    let (_, rest, _) = pairlist_parts(heap, args)
                        .ok_or(EvalError::UnsupportedForm("wrong argument count"))?;
                    let actual = operands.len() - 1;
                    let values = r_core::prim::eval_args_rooted(
                        heap, interner, rest, caller_env, actual, &roots,
                    )?;
                    if actual != registration.arity as usize {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            actual,
                            registration.arity as usize,
                        ));
                    }
                    return r_graphics::vector_device_external(
                        heap,
                        interner,
                        &values,
                        registration.symbol == "PDF",
                    );
                }
                if registration.package == "grDevices" && registration.symbol == "devsize" {
                    // registration::invoke has already forced any extra actuals
                    // and checked the registered zero arity.
                    return r_graphics::device_size_external(heap, interner, caller_env);
                }
                if registration.package == "grDevices" && registration.symbol == "devcap" {
                    if operands.len() != 2 {
                        return Err(incorrect_foreign_count("devcap", operands.len() - 1, 1));
                    }
                    let template = eval(heap, interner, operands[1], caller_env)?;
                    force_if_promise(heap, interner, template)?;
                    return r_graphics::device_capabilities(heap, interner, caller_env);
                }
                if registration.package == "grDevices"
                    && registration.symbol == "devcontrol"
                    && operands.len() == 2
                {
                    let flag = eval(heap, interner, operands[1], caller_env)?;
                    let flag = gnu_boolean_scalar(heap, interner, flag)?;
                    heap.graphics.set_display_list_recording(flag);
                    heap.eval.visible = false;
                    return Ok(ValueId::NIL);
                }
                if registration.package == "grDevices"
                    && registration.symbol == "devholdflush"
                    && operands.len() == 2
                {
                    // Devices without a holdflush callback answer zero exactly
                    // as GNU's devholdflush fallback. The headless device is
                    // such a device: accepting the call is what lets the
                    // package's R-level plotting methods bracket their output
                    // with dev.hold()/on.exit(dev.flush()).
                    let level = eval(heap, interner, operands[1], caller_env)?;
                    let _ = force_if_promise(heap, interner, level)?;
                    return Ok(heap.alloc(RObject::Integer(vec![0])));
                }
                if registration.package == "utils" && registration.symbol == "unzip" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return unzip_native_adapter(heap, interner, &values);
                }
                if registration.package == "utils"
                    && matches!(registration.symbol, "countfields" | "readtablehead")
                {
                    let roots = heap.eval.eval_roots.frame();
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(roots.protect(force_if_promise(heap, interner, value)?));
                    }
                    if registration.symbol == "readtablehead" {
                        return super::super::connections::table_header::read(
                            heap, interner, &values, caller_env,
                        );
                    }
                    return countfields_native_adapter(heap, interner, &values);
                }
                if registration.package == "utils" && registration.symbol == "octsize" {
                    if operands.len() != 2 {
                        return Err(incorrect_foreign_count("octsize", operands.len() - 1, 1));
                    }
                    let val = eval(heap, interner, operands[1], caller_env)?;
                    let val = force_if_promise(heap, interner, val)?;
                    let mut s = first_real(heap, val)?;
                    if !s.is_finite() || s < 0.0 {
                        return Err(EvalError::Condition(
                            "size must be finite and >= 0".to_string(),
                        )
                        .into());
                    }
                    let mut ra = [0u8; 11];
                    for i in 0..11 {
                        let s2 = (s / 8.0).floor();
                        let t = s - 8.0 * s2;
                        s = s2;
                        ra[10 - i] = (48.0 + t) as u8;
                    }
                    return Ok(heap.alloc(RObject::Raw(ra.to_vec())));
                }
                if registration.package == "stats" && registration.symbol == "call_dqags" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return integrate_dqags_native_adapter(heap, interner, &values);
                }
                if registration.package == "stats" && registration.symbol == "call_dqagi" {
                    let mut values = Vec::new();
                    for expr in &operands[1..] {
                        let value = eval(heap, interner, *expr, caller_env)?;
                        values.push(force_if_promise(heap, interner, value)?);
                    }
                    return integrate_dqagi_native_adapter(heap, interner, &values);
                }
            }
        }
    }
    if primitive == DOT_EXTERNAL2 {
        let raw = raw_args(heap, args);
        if raw.is_empty() {
            return Err(EvalError::TypeError(".External2 requires a routine").into());
        }
        let first_value = eval(heap, interner, raw[0], caller_env)?;
        let first = force_if_promise(heap, interner, first_value)?;
        if let Some(registration) = native_registration_of(heap, first) {
            let roots = heap.eval.eval_roots.frame();
            roots.protect(first);
            roots.protect(args);
            roots.protect(caller_env);
            let mut values = Vec::new();
            for expr in &raw[1..] {
                let value = eval(heap, interner, *expr, caller_env)?;
                let value = force_if_promise(heap, interner, value)?;
                roots.protect(value);
                values.push(value);
            }
            // .External2 has GNU's PRIMPRINT=2. As in eval.c, initialize
            // visibility after evaluating the arguments. The native entry
            // can then make its own result invisible.
            heap.eval.visible = true;
            return match (registration.package, registration.symbol) {
                ("grDevices", "devAskNewPage") => {
                    let &[ask] = values.as_slice() else {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            1,
                        ));
                    };
                    r_graphics::dev_ask_new_page(heap, interner, ask, caller_env)
                }
                ("grDevices", "contourLines") => {
                    if values.len() != 4 {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            4,
                        ));
                    }
                    super::super::contour_grid(heap, interner, &values, caller_env, false)
                }
                ("graphics", "C_locator" | "C_identify") => {
                    input::query(heap, interner, registration.symbol, &values, caller_env)
                }
                ("graphics", "C_plot_new") => {
                    if !values.is_empty() {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            0,
                        ));
                    }
                    plot_new_primitive(heap, interner, ValueId::NIL, caller_env)
                }
                ("grDevices", "getGraphicsEventEnv" | "setGraphicsEventEnv") => {
                    let count = registration.arity as usize;
                    if values.len() != count {
                        return Err(incorrect_foreign_count(
                            registration.symbol,
                            values.len(),
                            count,
                        ));
                    }
                    // Argument evaluation can run R code that closes the requested
                    // device or makes another one current. Resolve the numbered
                    // slot only after forcing every argument, as in gevents.c.
                    let number = first_as_integer(heap, values[0]);
                    if !(2..=64).contains(&number) {
                        return Err(EvalError::TypeError("invalid graphical device number").into());
                    }
                    if !heap.graphics.device_number_open(number as usize) {
                        return Err(EvalError::TypeError("invalid device").into());
                    }
                    // Portable output devices have no mouse, key or idle event
                    // source. They never retain a callback environment.
                    if let Some(&env) = values.get(1) {
                        if !matches!(heap.object(env), Some(RObject::Environment { .. })) {
                            return Err(EvalError::TypeError("internal error").into());
                        }
                        return Err(EvalError::TypeError(
                            "this graphics device does not support event handling",
                        )
                        .into());
                    }
                    Ok(ValueId::NIL)
                }
                ("grDevices", "getSnapshot") if values.is_empty() => {
                    r_graphics::graphics_snapshot(heap, interner)
                }
                ("grDevices", "playSnapshot") if values.len() == 1 => {
                    r_graphics::play_graphics_snapshot(heap, interner, values[0])
                }
                ("utils", "writetable") => write_table::write(heap, interner, &values),
                ("utils", "edit") if values.len() == 4 => {
                    return edit_native_adapter(heap, interner, &values);
                }
                ("tools", "parseRd") => rd::parse_rd_external(heap, interner, &values, caller_env),
                ("tools", "parseLatex") => latex::parse_latex_external(heap, interner, &values),
                ("stats", "modelmatrix") => {
                    // The terms object is language. Pass the already evaluated
                    // arguments as values and resolve the private implementation
                    // in stats, even if a caller masks its name.
                    let ns = roots.protect(load_namespace_impl(heap, interner, "stats")?);
                    let symbol = interner.intern_symbol(".mm.build");
                    let binding = r_core::env::lookup_in_frame(heap, ns, symbol)
                        .ok_or(EvalError::NotCallable)?;
                    let fun = roots.protect(force_if_promise(heap, interner, binding.value)?);
                    let Some(RObject::Closure { formals, body, env }) = heap.object(fun).cloned()
                    else {
                        return Err(EvalError::NotCallable.into());
                    };
                    // model.c runs in the active R caller. Evaluate the
                    // private algorithm with its own lexical bindings but
                    // without adding a second caller to warnings or traceback.
                    // Both registered arguments are required and already forced.
                    let frame = roots.protect(r_core::env::new_environment(heap, env));
                    let mut params = formals;
                    for &value in &values {
                        let Some((_, next, tag)) = pairlist_parts(heap, params) else {
                            return Err(EvalError::NotCallable.into());
                        };
                        let Some(RObject::Symbol { name, .. }) = heap.object(tag) else {
                            return Err(EvalError::NotCallable.into());
                        };
                        let symbol = *name;
                        r_core::env::define(heap, frame, symbol, value)
                            .map_err(|_| EvalError::NotCallable)?;
                        params = next;
                    }
                    if params != ValueId::NIL {
                        return Err(EvalError::NotCallable.into());
                    }
                    eval(heap, interner, body, frame)
                }
                ("stats", "zeroin2") => {
                    stats_direct::brent::root(heap, interner, &values, caller_env)
                }
                ("stats", "do_fmin") => {
                    stats_direct::brent::minimize(heap, interner, &values, caller_env)
                }
                ("stats", "nlm") if values.len() == 11 => {
                    let call_args = value_pairlist(heap, &values);
                    nlm_fit_primitive(heap, interner, call_args, caller_env)
                }
                ("stats", "optimhess") if values.len() == 4 => {
                    return optimhess_native_adapter(heap, interner, &values, caller_env);
                }
                ("stats", "optim") if values.len() == 7 => {
                    let method = match heap.object(values[3]) {
                        Some(RObject::String(names)) if !names.is_empty() => {
                            interner.string_text(names[0]).to_string()
                        }
                        _ => String::new(),
                    };
                    if method == "Nelder-Mead" {
                        return optim_nm_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "CG" {
                        return optim_cg_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "SANN" {
                        return optim_sann_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method == "BFGS" {
                        return optim_bfgs_native_adapter(heap, interner, &values, caller_env);
                    }
                    if method != "L-BFGS-B" {
                        return Err(EvalError::TypeError(
                            "registered native routine is not wired for this optim method",
                        )
                        .into());
                    }
                    // GNU's external argument order is par/fn/gr/method/con/lower/upper;
                    // the L-BFGS-B driver consumes par/fn/gr/lower/upper/con.
                    let reordered = [
                        values[0], values[1], values[2], values[5], values[6], values[4],
                    ];
                    let call_args = value_pairlist(heap, &reordered);
                    r_stats::optimlbfgsb::primitive(heap, interner, call_args, caller_env)
                }
                _ => Err(EvalError::TypeError("registered native routine is not wired").into()),
            };
        }
    }
    if primitive == DOT_C {
        let raw_tagged = raw_args_tagged(heap, args);
        if !raw_tagged.is_empty() {
            let first_value = eval(heap, interner, raw_tagged[0].0, caller_env)?;
            let first = force_if_promise(heap, interner, first_value)?;
            if let Some(registration) = native_registration_of(heap, first)
                && ((registration.package == "stats"
                    && matches!(
                        registration.symbol,
                        "loess_raw"
                            | "loess_dfit"
                            | "loess_dfitse"
                            | "loess_ifit"
                            | "loess_ise"
                            | "HoltWinters"
                            | "multi_burg"
                            | "multi_yw"
                            | "rcont2"
                            | "kmeans_Lloyd"
                            | "kmeans_MacQueen"
                    ))
                    || (registration.package == "nnet" && registration.interface == "C")
                    || (registration.package == "tools" && registration.symbol == "Renctest"))
            {
                let (native_tagged, naok) =
                    strip_dotcode_controls(heap, interner, &raw_tagged[1..], caller_env)?;
                let roots = heap.eval.eval_roots.frame();
                let mut values = Vec::new();
                for (expr, _) in &native_tagged {
                    let value = eval(heap, interner, *expr, caller_env)?;
                    let forced = force_if_promise(heap, interner, value)?;
                    roots.protect(forced);
                    values.push(r_core::prim::materialize_operand(heap, forced)?);
                }
                check_dotcode_buffers(heap, interner, &values, naok)?;
                if registration.package == "nnet" {
                    return nnet::call(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        registration.symbol,
                    );
                }
                if registration.package == "tools" && registration.symbol == "Renctest" {
                    return renctest_c_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "HoltWinters" {
                    return holtwinters_c_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "multi_yw" {
                    return ar::multi_yw(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "multi_burg" {
                    return multi_burg_c_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "rcont2" {
                    return rcont2_c_native_adapter(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        caller_env,
                    );
                }
                if matches!(registration.symbol, "kmeans_Lloyd" | "kmeans_MacQueen") {
                    return kmeans_simple_c_native_adapter(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        registration.symbol,
                    );
                }
                return loess_c_native_adapter(
                    heap,
                    interner,
                    &native_tagged,
                    &values,
                    registration.symbol,
                );
            }
        }
    }
    if primitive == DOT_FORTRAN {
        let raw_tagged = raw_args_tagged(heap, args);
        if !raw_tagged.is_empty() {
            let first_value = eval(heap, interner, raw_tagged[0].0, caller_env)?;
            let first = force_if_promise(heap, interner, first_value)?;
            if let Some(registration) = native_registration_of(heap, first)
                && (registration.package == "base"
                    || (registration.package == "KernSmooth" && registration.symbol == "linbin")
                    || (registration.package == "stats"
                        && matches!(
                            registration.symbol,
                            "eureka"
                                | "stl"
                                | "lowesw"
                                | "lowesp"
                                | "pppred"
                                | "supsmu"
                                | "setsmu"
                                | "setppr"
                                | "smart"
                                | "hclust"
                                | "hcass2"
                                | "kmns"
                        )))
            {
                let (native_tagged, naok) =
                    strip_dotcode_controls(heap, interner, &raw_tagged[1..], caller_env)?;
                let roots = heap.eval.eval_roots.frame();
                let mut values = Vec::new();
                for (expr, _) in &native_tagged {
                    let value = eval(heap, interner, *expr, caller_env)?;
                    let forced = force_if_promise(heap, interner, value)?;
                    roots.protect(forced);
                    values.push(roots.protect(r_core::prim::materialize_operand(heap, forced)?));
                }
                check_dotcode_buffers(heap, interner, &values, naok)?;
                if registration.package == "KernSmooth" {
                    return kernsmooth_linbin(heap, interner, &native_tagged, &values);
                }
                if registration.package == "base" {
                    return linpack::dispatch(
                        heap,
                        interner,
                        &native_tagged,
                        &values,
                        registration.symbol,
                    );
                }
                if registration.symbol == "eureka" {
                    return ar::eureka(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "stl" {
                    return stl_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "pppred" {
                    return pppred_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "supsmu" {
                    return supsmu_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "setsmu" {
                    return setsmu_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "setppr" {
                    return setppr_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "smart" {
                    return smart_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "hclust" {
                    return hclust_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "kmns" {
                    return kmns_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                if registration.symbol == "hcass2" {
                    return hcass2_fortran_native_adapter(heap, interner, &native_tagged, &values);
                }
                return loess_fortran_native_adapter(
                    heap,
                    interner,
                    &native_tagged,
                    &values,
                    registration.symbol,
                );
            }
        }
    }
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    let name = operands
        .first()
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let family = if primitive == DOT_FORTRAN {
        "Fortran"
    } else {
        "C"
    };
    Err(EvalError::Condition(format!("{family} symbol name \"{name}\" not in load table")).into())
}
