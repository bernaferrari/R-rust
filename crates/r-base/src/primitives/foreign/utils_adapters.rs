use super::*;

pub(in crate::primitives) fn grdevices_gaxispars_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 3 {
        return Err(incorrect_foreign_count("R_GAxisPars", values.len(), 3));
    }
    let usr = coerce_to_real_vec(heap, interner, values[0]);
    if usr.len() != 2 {
        return Err(EvalError::Condition("'usr' must be numeric of length 2".to_string()).into());
    }
    let mut min = usr[0];
    let mut max = usr[1];
    let logflag = logical_scalar(heap, values[1]);
    let mut n = first_real(heap, values[2])? as i32;
    r_core::graphics::axis_scales::g_axis_pars(
        &mut min,
        &mut max,
        &mut n,
        logflag,
        0,
        &mut Vec::new(),
    )
    .map_err(EvalError::Condition)?;

    let axp = heap.alloc(RObject::Real(vec![min, max]));
    let n_val = heap.alloc(RObject::Integer(vec![n]));
    let ans = heap.alloc(RObject::List(vec![axp, n_val]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("axp"),
        interner.intern_string("n"),
    ]));
    Ok(r_core::prim::copy_with_attrib(
        heap, interner, ans, "names", names,
    )?)
}

pub(in crate::primitives) fn grdevices_create_at_vector_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 4 {
        return Err(incorrect_foreign_count("R_CreateAtVector", values.len(), 4));
    }
    let axp = coerce_to_real_vec(heap, interner, values[0]);
    let usr = coerce_to_real_vec(heap, interner, values[1]);
    if axp.len() != 3 {
        return Err(EvalError::Condition("'axp' must be numeric of length 3".to_string()).into());
    }
    if usr.len() != 2 {
        return Err(EvalError::Condition("'usr' must be numeric of length 2".to_string()).into());
    }
    let nint = first_real(heap, values[2])? as i32;
    let logflag = logical_scalar(heap, values[3]);
    let mut warnings = Vec::new();
    let at = r_core::graphics::axis_scales::create_at_vector(
        [axp[0], axp[1], axp[2]],
        [usr[0], usr[1]],
        nint,
        logflag,
        &mut warnings,
    )
    .map_err(EvalError::Condition)?;
    for message in warnings {
        r_math::error::warn_message_to(&message, &mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(at)))
}

/// GNU `do_edit` (`src/main/edit.c`) for `.External2(C_edit, name, file, title, editor)`.
pub(super) fn edit_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    system::require_host_process(heap)?;
    let x = values[0];
    let saved_env = match heap.object(x) {
        Some(RObject::Closure { env, .. }) => Some(*env),
        _ => None,
    };
    let filename = match heap.object(values[1]) {
        Some(RObject::String(items)) if !items.is_empty() => {
            let text = interner.string_text(items[0]);
            if text.is_empty() {
                std::env::temp_dir()
                    .join(format!("Redit_{}.R", std::process::id()))
                    .to_string_lossy()
                    .into_owned()
            } else {
                text.to_string()
            }
        }
        _ => return Err(EvalError::TypeError("invalid argument to edit()").into()),
    };
    let editor = match heap.object(values[3]) {
        Some(RObject::String(items)) if !items.is_empty() => {
            let cmd = interner.string_text(items[0]);
            if cmd.is_empty() {
                return Err(EvalError::TypeError("argument 'editor' is not set").into());
            }
            cmd.to_string()
        }
        _ => return Err(EvalError::TypeError("argument 'editor' type not valid").into()),
    };
    #[cfg(target_arch = "wasm32")]
    let _ = &editor;
    if x != ValueId::NIL && !matches!(heap.object(x), Some(RObject::Nil)) {
        let deparsed = r_core::print::deparse_with_width_control(
            heap,
            interner,
            x,
            true,
            60,
            r_core::print::DEFAULT_DEPARSE_OPTS,
        );
        let mut content = deparsed;
        if !content.ends_with('\n') {
            content.push('\n');
        }
        std::fs::write(&filename, content.as_bytes())
            .map_err(|_| EvalError::Condition("unable to open file".to_string()))?;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let shell_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let editcmd = format!("{} {}", shell_quote(&editor), shell_quote(&filename));
        let output = system::child_command(heap, "sh")?
            .arg("-c")
            .arg(&editcmd)
            .output()
            .map_err(|_| EvalError::Condition(format!("problem with running editor {editor}")))?;
        if !output.stdout.is_empty() {
            heap.io.emit_bytes(&output.stdout);
        }
        if !output.stderr.is_empty() {
            heap.io.emit_bytes(&output.stderr);
        }
        if !output.status.success() {
            return Err(
                EvalError::Condition(format!("problem with running editor {editor}")).into(),
            );
        }
    }
    let source = std::fs::read_to_string(&filename)
        .map_err(|_| EvalError::Condition("unable to open file to read".to_string()))?;
    let expressions = r_core::parser::parse_native_expressions(&source, heap, interner)
        .map_err(|error| EvalError::Condition(error.to_string()))?;
    let mut result = ValueId::NIL;
    let global_env = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
    for expr in expressions {
        result = eval(heap, interner, expr, global_env)?;
    }
    if let Some(env) = saved_env
        && let Some(RObject::Closure {
            env: target_env, ..
        }) = heap.object_mut(result)
    {
        *target_env = env;
    }
    Ok(result)
}
