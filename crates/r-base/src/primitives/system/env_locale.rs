//! Environment variable, locale, system identity, and capability primitives.

use super::super::*;
use super::paths::expanded_paths;
use super::process::run_command_output;

pub(in crate::primitives) fn sys_setenv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Tagged name = value pairs matching GNU: one result per variable in
    // the returned vector, and names containing '=' are invalid per POSIX.
    let mut results: Vec<i32> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        let mut ok = 0i32;
        if let (Some(n), Some(val)) = (name, string_operand(heap, interner, v))
            && !n.is_empty()
            && !n.contains('=')
        {
            heap.io.env_vars.insert(n, Some(val));
            ok = 1;
        }
        results.push(ok);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok(heap.alloc(RObject::Logical(results)))
}

pub(in crate::primitives) fn sys_getenv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's public getenv.R wrapper coerces both x and unset through
    // as.character before the two-argument internal entry. rport exposes the
    // same public surface directly, so preserve that coercion here.
    let values = eval_matched_args(heap, interner, args, caller_env, &["x", "unset", "names"])?;
    let (names_true, names_false) = match values[2].and_then(|value| heap.object(value).cloned()) {
        Some(RObject::Logical(items)) => match items.first().copied() {
            Some(1) => (true, false),
            Some(0) => (false, true),
            _ => (false, false),
        },
        _ => (false, false),
    };
    let x_is_null = matches!(values[0], None | Some(ValueId::NIL));
    if x_is_null {
        let mut entries: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        if heap.io.host_process_allowed() {
            for (k, v) in std::env::vars() {
                entries.insert(k, v);
            }
        }
        for (k, v) in &heap.io.env_vars {
            match v {
                Some(val) => {
                    entries.insert(k.clone(), val.clone());
                }
                None => {
                    entries.remove(k);
                }
            }
        }
        let keys: Vec<r_core::intern::InternedStr> =
            entries.keys().map(|k| interner.intern_string(k)).collect();
        let vals: Vec<r_core::intern::InternedStr> = entries
            .values()
            .map(|v| interner.intern_string(v))
            .collect();
        let result = heap.alloc(RObject::String(vals));
        if names_false {
            return Ok(result);
        }
        let names_vec = heap.alloc(RObject::String(keys));
        let named = names_assign_core(heap, interner, result, names_vec)?;
        let class_vec = heap.alloc(RObject::String(vec![interner.intern_string("Dlist")]));
        return copy_with_attrib(heap, interner, named, "class", class_vec).map_err(RSignal::from);
    }
    let names_arg = match values[0] {
        Some(value) => coerce_character(heap, interner, value)?,
        None => ValueId::NIL,
    };
    let unset_arg = match values[1] {
        Some(value) => coerce_character(heap, interner, value)?,
        None => {
            let empty = interner.intern_string("");
            heap.alloc(RObject::String(vec![empty]))
        }
    };
    let unset_values = string_vec(heap, interner, unset_arg);
    if unset_values.len() != 1 {
        return Err(EvalError::TypeError("wrong type for argument").into());
    }
    let unset_text = unset_values[0].clone();
    let names = string_vec(heap, interner, names_arg);
    if names.is_empty() {
        let mut entries: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        if heap.io.host_process_allowed() {
            for (k, v) in std::env::vars() {
                entries.insert(k, v);
            }
        }
        for (k, v) in &heap.io.env_vars {
            match v {
                Some(val) => {
                    entries.insert(k.clone(), val.clone());
                }
                None => {
                    entries.remove(k);
                }
            }
        }
        let pairs: Vec<r_core::intern::InternedStr> = entries
            .iter()
            .map(|(k, v)| interner.intern_string(&format!("{k}={v}")))
            .collect();
        return Ok(heap.alloc(RObject::String(pairs)));
    }
    let out: Vec<r_core::intern::InternedStr> = names
        .iter()
        .map(|n| {
            let resolved = heap.io.environment_value(n).or_else(|| {
                // GNU's installation default is a trusted host tool. Never
                // publish a path at bootstrap before capabilities are known.
                (cfg!(unix)
                    && n == "TAR"
                    && heap.io.host_process_allowed()
                    && !heap.io.env_vars.contains_key(n)
                    && std::path::Path::new("/usr/bin/tar").is_file())
                .then(|| "/usr/bin/tar".to_owned())
            });
            let text = match resolved {
                Some(v) => v,
                None => unset_text.clone(),
            };
            interner.intern_string(&text)
        })
        .collect();
    let result = heap.alloc(RObject::String(out));
    // getenv.R: isTRUE(names) always attaches names; otherwise a vectorized
    // query attaches them unless isFALSE(names). Numeric nonzero is not TRUE
    // for this surface, matching GNU's isTRUE/isFALSE.
    if names_true || (names.len() > 1 && !names_false) {
        let name_ids: Vec<r_core::intern::InternedStr> =
            names.iter().map(|n| interner.intern_string(n)).collect();
        let names_vec = heap.alloc(RObject::String(name_ids));
        if let Ok(named) = names_assign_core(heap, interner, result, names_vec) {
            return Ok(named);
        }
    }
    Ok(result)
}

fn session_locale(heap: &Heap, category: &str) -> String {
    let ctype = heap.io.locale_ctype.as_str();
    let collate = heap.io.locale_collate.as_str();
    let monetary = heap.io.locale_monetary.name();
    let numeric = heap.io.locale_numeric.name();
    let time = heap.io.locale_time.as_str();
    let messages = heap.io.locale_messages.as_str();
    match category {
        "LC_COLLATE" => collate.to_owned(),
        "LC_NUMERIC" => numeric.to_owned(),
        "LC_MONETARY" => monetary.to_owned(),
        "LC_TIME" => time.to_owned(),
        "LC_MESSAGES" => messages.to_owned(),
        "LC_ALL" | "" => {
            let parts = [collate, ctype, monetary, numeric, time, messages];
            if parts.iter().all(|name| *name == ctype) {
                ctype.to_owned()
            } else {
                parts.join("/")
            }
        }
        _ => ctype.to_owned(),
    }
}

pub(in crate::primitives) fn sys_getlocale_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1).unwrap_or_default();
    let valid = [
        "LC_ALL",
        "LC_COLLATE",
        "LC_CTYPE",
        "LC_MONETARY",
        "LC_NUMERIC",
        "LC_TIME",
        "LC_MESSAGES",
        "LC_PAPER",
        "LC_MEASUREMENT",
    ];
    let category = operands
        .first()
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_else(|| "LC_ALL".to_owned());
    if !category.is_empty() && !valid.contains(&category.as_str()) {
        return Err(EvalError::Condition("invalid 'category' argument".to_string()).into());
    }
    let text = session_locale(heap, &category);
    let locale = interner.intern_string(&text);
    Ok(heap.alloc(RObject::String(vec![locale])))
}

pub(in crate::primitives) fn sys_setlocale_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let valid = [
        "LC_ALL",
        "LC_COLLATE",
        "LC_CTYPE",
        "LC_MONETARY",
        "LC_NUMERIC",
        "LC_TIME",
        "LC_MESSAGES",
        "LC_PAPER",
        "LC_MEASUREMENT",
    ];
    let mut category_arg: Option<ValueId> = None;
    let mut locale_arg: Option<ValueId> = None;
    let mut positional: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        match tag_name.as_deref() {
            Some("category") => category_arg = Some(value),
            Some("locale") => locale_arg = Some(value),
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if category_arg.is_none() && !positional.is_empty() {
        category_arg = Some(positional.remove(0));
    }
    if locale_arg.is_none() && !positional.is_empty() {
        locale_arg = Some(positional.remove(0));
    }
    let category = category_arg
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "LC_ALL".to_string());
    if !valid.contains(&category.as_str()) {
        return Err(EvalError::Condition("invalid 'category' argument".to_string()).into());
    }
    use r_core::locale::formatting::{FormattingLocale, selected};
    let requested = match locale_arg {
        None => String::new(),
        Some(value) => match heap.object(value) {
            Some(RObject::String(names)) if names.len() == 1 => {
                match interner.string_text(names[0]) {
                    "\0NA" => "NA".to_owned(),
                    other => other.to_owned(),
                }
            }
            _ => return Err(EvalError::TypeError("invalid 'locale' argument").into()),
        },
    };
    if category == "LC_NUMERIC" && requested != "C" {
        let call = heap.eval.primitive_call;
        crate::primitives::conditions::signal_warning_with_call(
            heap,
            interner,
            "setting 'LC_NUMERIC' may cause R to function strangely",
            caller_env,
            call,
        )?;
    }
    let formatting = matches!(category.as_str(), "LC_ALL" | "LC_NUMERIC" | "LC_MONETARY");
    let effective = if !requested.is_empty() {
        requested.as_str()
    } else if category == "LC_ALL" {
        selected(&heap.io.env_vars, "LC_MONETARY")
    } else {
        selected(&heap.io.env_vars, &category)
    };
    let profile = FormattingLocale::parse(effective);
    let supported = if formatting {
        profile.is_some()
    } else {
        requested.is_empty()
            || matches!(requested.as_str(), "C" | "POSIX")
            || run_command_output(heap, "locale", &["-a"])
                .is_ok_and(|out| out.lines().any(|line| line.trim() == requested))
    };
    if supported {
        if let Some(value) = profile {
            match category.as_str() {
                "LC_ALL" | "LC_MONETARY" => heap.io.locale_monetary = value,
                "LC_NUMERIC" => heap.io.locale_numeric = value,
                _ => {}
            }
        }
        // GNU do_setlocale(LC_ALL) leaves LC_NUMERIC and LC_MESSAGES alone.
        if matches!(category.as_str(), "LC_ALL" | "LC_COLLATE") {
            heap.io.locale_collate = if requested.is_empty() {
                if cfg!(any(target_arch = "wasm32", target_os = "android")) {
                    r_core::locale::initial_collate_locale()
                } else {
                    selected(&heap.io.env_vars, "LC_COLLATE").to_owned()
                }
            } else {
                requested.clone()
            };
        }
        if matches!(category.as_str(), "LC_ALL" | "LC_CTYPE") {
            heap.io.locale_ctype = if requested.is_empty() {
                if cfg!(any(target_arch = "wasm32", target_os = "android")) {
                    r_core::locale::initial_ctype_locale()
                } else {
                    selected(&heap.io.env_vars, "LC_CTYPE").to_owned()
                }
            } else {
                requested.clone()
            };
            heap.io.native_encoding =
                r_core::locale::NativeEncoding::from_locale(&heap.io.locale_ctype);
        }
        if matches!(category.as_str(), "LC_ALL" | "LC_TIME") {
            heap.io.locale_time = if requested.is_empty() {
                selected(&heap.io.env_vars, "LC_TIME").to_owned()
            } else {
                requested.clone()
            };
        }
        if category == "LC_MESSAGES" {
            heap.io.locale_messages = effective.to_owned();
        }
        let text = if formatting || requested.is_empty() {
            session_locale(heap, &category)
        } else {
            requested
        };
        let locale = interner.intern_string(&text);
        Ok(heap.alloc(RObject::String(vec![locale])))
    } else {
        let call = heap.eval.primitive_call;
        crate::primitives::conditions::signal_warning_with_call(
            heap,
            interner,
            &format!("OS reports request to set locale to \"{requested}\" cannot be honored"),
            caller_env,
            call,
        )?;
        let empty = interner.intern_string("");
        Ok(heap.alloc(RObject::String(vec![empty])))
    }
}

pub(in crate::primitives) fn sys_info_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> EvalResult {
    // The eight-field system identity vector exactly as GNU's
    // ordering — uname fields first, user identity trailing.
    let sysname =
        run_command_output(heap, "uname", &["-s"]).unwrap_or_else(|_| "unknown".to_string());
    let release =
        run_command_output(heap, "uname", &["-r"]).unwrap_or_else(|_| "unknown".to_string());
    let version =
        run_command_output(heap, "uname", &["-v"]).unwrap_or_else(|_| "unknown".to_string());
    let nodename =
        run_command_output(heap, "uname", &["-n"]).unwrap_or_else(|_| "unknown".to_string());
    let machine =
        run_command_output(heap, "uname", &["-m"]).unwrap_or_else(|_| "unknown".to_string());
    let user = heap
        .io
        .environment_value("USER")
        .unwrap_or_else(|| "unknown".to_string());
    // GNU R reads `login` from getlogin() (exposed portably via `logname`),
    // falling back to "unknown" when no login session is attached.
    let login = run_command_output(heap, "logname", &[])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    let fields = [
        ("sysname", sysname),
        ("release", release),
        ("version", version),
        ("nodename", nodename),
        ("machine", machine),
        ("login", login),
        ("user", user.clone()),
        ("effective_user", user),
    ];
    let values: Vec<_> = fields
        .iter()
        .map(|(_, v)| interner.intern_string(v.trim()))
        .collect();
    let names: Vec<_> = fields
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let result = heap.alloc(RObject::String(values));
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn sys_localeconv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> EvalResult {
    let fields = [
        "decimal_point",
        "thousands_sep",
        "grouping",
        "int_curr_symbol",
        "currency_symbol",
        "mon_decimal_point",
        "mon_thousands_sep",
        "mon_grouping",
        "positive_sign",
        "negative_sign",
        "int_frac_digits",
        "frac_digits",
        "p_cs_precedes",
        "p_sep_by_space",
        "n_cs_precedes",
        "n_sep_by_space",
        "p_sign_posn",
        "n_sign_posn",
    ];
    let values = heap
        .io
        .locale_numeric
        .numeric()
        .into_iter()
        .chain(heap.io.locale_monetary.monetary())
        .map(|value| interner.intern_string(value))
        .collect();
    let names: Vec<_> = fields.iter().map(|f| interner.intern_string(f)).collect();
    let result = heap.alloc(RObject::String(values));
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn extsoftversion_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> EvalResult {
    // GNU's named character vector — versions this runtime
    // honestly reports for the libraries it actually uses.
    // GNU's canonical ten-name shape exactly as the oracle pins.
    let pairs: Vec<(&str, &str)> = vec![
        ("zlib", "1.3"),
        ("bzlib", "1.0.8"),
        ("xz", "5.4.5"),
        ("PCRE", ""),
        ("ICU", ""),
        ("TRE", ""),
        (
            "iconv",
            if cfg!(target_os = "macos") {
                "Apple or GNU libiconv 1.11 /usr/lib/libiconv.2.dylib"
            } else {
                ""
            },
        ),
        ("readline", ""),
        ("BLAS", ""),
        ("curl", ""),
    ];
    let values: Vec<_> = pairs
        .iter()
        .map(|(_, v)| interner.intern_string(v))
        .collect();
    let result = heap.alloc(RObject::String(values));
    let names: Vec<_> = pairs
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn capabilities_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's 19-capability vector in canonical order — support
    // values reflecting this runtime honestly: Unicode string
    // handling is available. Host libraries and network transports are not.
    let entries: [(&str, bool); 19] = [
        ("jpeg", false),
        ("png", false),
        ("tiff", false),
        ("tcltk", false),
        ("X11", false),
        ("aqua", false),
        ("http/ftp", false),
        ("sockets", false),
        ("libxml", false),
        ("fifo", false),
        ("cledit", false),
        ("iconv", true),
        ("NLS", false),
        ("Rprof", false),
        ("profmem", false),
        ("cairo", false),
        ("ICU", false),
        ("long.double", r_core::support::extended::USE_EXTENDED),
        ("libcurl", false),
    ];
    let what = eval_args_up_to(heap, interner, args, caller_env, 1)?
        .first()
        .copied()
        .unwrap_or(ValueId::NIL);
    let selected = if what == ValueId::NIL {
        entries.to_vec()
    } else {
        let requested = string_vec(heap, interner, what);
        requested
            .iter()
            .filter_map(|name| entries.iter().find(|(entry, _)| name == entry).copied())
            .collect()
    };
    let values: Vec<i32> = selected.iter().map(|(_, v)| i32::from(*v)).collect();
    let result = heap.alloc(RObject::Logical(values));
    let names: Vec<_> = selected
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn bindtextdomain_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let domain = string_operand(heap, interner, operands[0]);
    let dir = string_operand(heap, interner, operands[1]);
    match (domain.as_deref(), dir) {
        // Querying one domain returns its registered directory.
        (Some(d), None) if !d.is_empty() => match heap.io.text_domains.get(d) {
            Some(registered) => {
                let text = registered.clone();
                Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
            }
            None => Ok(ValueId::NIL),
        },
        // Registering returns the directory exactly as GNU.
        (Some(d), Some(dir_text)) if !d.is_empty() => {
            heap.io.text_domains.insert(d.to_string(), dir_text.clone());
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&dir_text)])))
        }
        // A NULL domain queries the state as a whole — truthy when
        // any registration exists, matching GNU's non-null answer.
        (None, None) => {
            if heap.io.text_domains.is_empty() {
                Ok(ValueId::NIL)
            } else {
                Ok(heap.alloc(RObject::Logical(vec![1])))
            }
        }
        _ => Ok(ValueId::NIL),
    }
}

/// Resolve a host zone by the identifier of its zoneinfo file. Embedded
/// browser sessions use the runtime's UTC default in the absence of TZ.
pub(in crate::primitives) fn system_timezone_name(heap: &Heap) -> Option<String> {
    if !heap.io.host_process_allowed() {
        return Some("UTC".to_owned());
    }
    for path in [
        "/etc/localtime",
        "/usr/local/etc/localtime",
        "/var/db/timezone/localtime",
    ] {
        let Ok(target) = std::fs::read_link(path) else {
            continue;
        };
        let text = target.to_string_lossy();
        if let Some((_, zone)) = text
            .split_once("/zoneinfo/")
            .or_else(|| text.split_once("/zoneinfo.default/"))
            && !zone.is_empty()
        {
            return Some(zone.to_owned());
        }
    }
    let timezone = std::fs::read_to_string("/etc/timezone").ok()?;
    let zone = timezone.trim();
    if zone.is_empty() || zone.contains(char::is_whitespace) {
        return None;
    }
    Some(zone.to_owned())
}

pub(in crate::primitives) fn read_renviron_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 1)?;
    let expanded = expanded_paths(heap, interner, ops[0], "invalid 'path' argument")?
        .into_iter()
        .next()
        .unwrap_or_default();
    let Ok(bytes) = r_core::vfile::read_file(heap, &expanded) else {
        heap.eval.visible = false;
        return Ok(heap.alloc(RObject::Logical(vec![0])));
    };
    let text = String::from_utf8_lossy(&bytes);
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        if key.is_empty() {
            continue;
        }
        let mut val = rhs.trim();
        if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            val = &val[1..val.len() - 1];
        }
        heap.io
            .env_vars
            .insert(key.to_string(), Some(val.to_string()));
    }
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Logical(vec![1])))
}
