//! File I/O, connections, printing/formatting, serialization, packages, locale, and system calls.

use super::super::connections::{
    cat_internal_primitive, close_primitive, file_copy_primitive, file_exists_primitive,
    file_path_primitive, file_primitive, file_remove_primitive, file_rename_primitive,
    gzcon_primitive, isopen_primitive, mem_compress_primitive, mem_decompress_primitive,
    open_file_connection, rawconnection_primitive, rawconnectionvalue_primitive, readbin_primitive,
    readchar_primitive, readlines_primitive, scan_primitive, sink_primitive, writebin_primitive,
    writechar_primitive, writelines_primitive,
};
use super::super::datetime::{as_posixlt_primitive, strptime_primitive};
use super::super::options::options_primitive;
use super::super::packages::{
    asnamespace_primitive, library_primitive, ns_get_primitive, rport_attachnamespace_primitive,
    rport_isnamespaceloaded_primitive, rport_loadednamespaces_primitive,
    rport_loadnamespace_primitive, source_primitive,
};
use super::super::printing::{
    formatc_primitive, print_default_internal_primitive, sprintf_primitive,
};
use super::super::serialization::{
    data_primitive, load_primitive, read_rds_primitive, save_primitive, save_rds_primitive,
    serialize_primitive, unserialize_primitive,
};
use super::super::system::{
    path_expand_primitive, system_time_primitive, system2_primitive, tempfile_primitive,
};
use super::super::{
    connections, dataframe, datetime, options, packages, printing, serialization, system,
    version_info,
};
use r_core::attrib::string_vec;
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_args, named_list, string_operand};
use r_core::primitive_ids::{
    AS_POSIXCT, AS_POSIXLT, ASNAMESPACE, BASENAME, BINDTEXTDOMAIN, BZFILE, CAPABILITIES,
    CAPTURE_OUTPUT, CAT, CLOSE_FN, DATA_FN, DATE_FN, DEPARSE1, DGET, DIR_CREATE, DIR_EXISTS,
    DIRNAME, DPUT, EXTSOFTVERSION, FILE_ACCESS, FILE_APPEND, FILE_CHOOSE, FILE_COPY, FILE_CREATE,
    FILE_EXISTS, FILE_FN, FILE_INFO, FILE_LINK, FILE_PATH, FILE_REMOVE, FILE_RENAME, FILE_SYMLINK,
    FIND_PACKAGE, FLUSH_FN, FORMAT, FORMAT_DF, FORMAT_INFO, FORMATC, GET_OPTION, GET_RVERSION,
    GETTEXT, GETWD, GZCON, GZFILE, IS_LOADED, ISOPEN, L10N_INFO, LIB_PATHS, LIBRARY, LIST_DIRS,
    LIST_FILES, LOAD, MEM_COMPRESS, MEM_DECOMPRESS, NGETTEXT, NORMALIZE_PATH, NS_GET, NS_GET3,
    OLSONNAMES, OPTIONS_FN, PATH_EXPAND, PRETTYNUM, PRINT, PRINT_DEFAULT_INTERNAL, PROC_TIME,
    PUSH_BACK_LENGTH, PrimitiveId, R_VERSION_FN, RAWCONNECTION, RAWCONNECTION_VALUE, READ_RDS,
    READBIN, READCHAR, READLINES, REQUIRE, RPORT_ATTACHNAMESPACE, RPORT_ISNAMESPACELOADED,
    RPORT_LOADEDNAMESPACES, RPORT_LOADNAMESPACE, RPORT_PACKAGE_VERSION, SAVE, SAVE_RDS, SCAN,
    SERIALIZE, SETWD, SINK, SINK_NUMBER, SOURCE, SPRINTF, STRPTIME, SYS_CHMOD, SYS_DATE,
    SYS_GETENV, SYS_GETLOCALE, SYS_GETPID, SYS_INFO, SYS_LOCALECONV, SYS_READLINK, SYS_SETENV,
    SYS_SETLOCALE, SYS_SOURCE, SYS_TIME, SYS_UMASK, SYS_UNSETENV, SYS_WHICH, SYSTEM, SYSTEM_FILE,
    SYSTEM_TIME, SYSTEM2, TEMPDIR, TEMPFILE, UNCFILL_POSIXLT, UNSERIALIZE, URL_FN, WRITEBIN,
    WRITECHAR, WRITELINES, XZFILE,
};
use r_graphics::prettynum_primitive;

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
        FILE_CHOOSE => {
            // GNU's headless cancellation exactly — the dialog cannot
            // complete without an interactive session, erroring the
            // user's cancellation surface verbatim.
            let _ = eval_args(heap, interner, args, caller_env, 1)?;
            Err(EvalError::Condition("file choice cancelled".to_string()).into())
        }
        CAT => cat_internal_primitive(heap, interner, args, caller_env),
        TEMPFILE => tempfile_primitive(heap, interner, args, caller_env),
        WRITELINES => writelines_primitive(heap, interner, args, caller_env),
        READLINES => readlines_primitive(heap, interner, args, caller_env),
        FILE_EXISTS => file_exists_primitive(heap, interner, args, caller_env),
        FILE_REMOVE => file_remove_primitive(heap, interner, args, caller_env),
        FILE_COPY => file_copy_primitive(heap, interner, args, caller_env),
        FILE_RENAME => file_rename_primitive(heap, interner, args, caller_env),
        FILE_PATH => file_path_primitive(heap, interner, args, caller_env),
        SPRINTF => sprintf_primitive(heap, interner, args, caller_env),
        SYS_SETENV => system::sys_setenv_builtin(heap, interner, args, caller_env),
        SYS_GETENV => system::sys_getenv_builtin(heap, interner, args, caller_env),
        SYS_UNSETENV => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let names = string_vec(heap, interner, operands[0]);
            let count = names.len();
            for name in names {
                heap.io.env_vars.insert(name, None);
            }
            // GNU's vector lattice exactly — one result per variable
            // exactly as the arrangement arranges.
            Ok(heap.alloc(RObject::Logical(vec![1; count.max(1)])))
        }
        DIR_CREATE => system::dir_create_builtin(heap, interner, args, caller_env),
        LIST_DIRS => system::list_dirs_builtin(heap, interner, args, caller_env),
        BASENAME | DIRNAME => system::path_component(heap, interner, args, caller_env, id),
        PRINT_DEFAULT_INTERNAL => {
            print_default_internal_primitive(heap, interner, args, caller_env)
        }
        FILE_FN => file_primitive(heap, interner, args, caller_env),
        GZFILE => connections::compressed_file_primitive(
            heap,
            interner,
            args,
            caller_env,
            connections::CompressionCodec::Gzip,
        ),
        BZFILE => connections::compressed_file_primitive(
            heap,
            interner,
            args,
            caller_env,
            connections::CompressionCodec::Bzip2,
        ),
        XZFILE => connections::compressed_file_primitive(
            heap,
            interner,
            args,
            caller_env,
            connections::CompressionCodec::Xz,
        ),
        MEM_COMPRESS => mem_compress_primitive(heap, interner, args, caller_env),
        MEM_DECOMPRESS => mem_decompress_primitive(heap, interner, args, caller_env),
        GZCON => gzcon_primitive(heap, interner, args, caller_env),
        PrimitiveId::SEEK_CONNECTION => connections::seek(heap, interner, args, caller_env),
        PrimitiveId::IS_SEEKABLE => connections::is_seekable(heap, interner, args, caller_env),
        PrimitiveId::GET_ALL_CONNECTIONS => {
            connections::get_all_connections(heap, interner, args, caller_env)
        }
        PrimitiveId::GET_CONNECTION => {
            connections::get_connection(heap, interner, args, caller_env)
        }
        PrimitiveId::SUMMARY_CONNECTION => {
            connections::connection_summary(heap, interner, args, caller_env)
        }
        ISOPEN => isopen_primitive(heap, interner, args, caller_env),
        CLOSE_FN => close_primitive(heap, interner, args, caller_env),
        FLUSH_FN => connections::flush_primitive(heap, interner, args, caller_env),
        WRITECHAR => writechar_primitive(heap, interner, args, caller_env),
        READCHAR => readchar_primitive(heap, interner, args, caller_env),
        STRPTIME => strptime_primitive(heap, interner, args, caller_env),
        AS_POSIXLT => as_posixlt_primitive(heap, interner, args, caller_env),
        UNCFILL_POSIXLT => datetime::uncfill_posixlt_primitive(heap, interner, args, caller_env),
        SYSTEM => system::system_builtin(heap, interner, args, caller_env),
        WRITEBIN => writebin_primitive(heap, interner, args, caller_env),
        READBIN => readbin_primitive(heap, interner, args, caller_env),
        URL_FN => {
            // file:// URLs delegate to the file-connection machinery
            // exactly as GNU's local-file scheme handling; network schemes
            // remain outside the slice.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            let spec = string_operand(heap, interner, operands[0]).unwrap_or_default();
            if let Some(path) = spec.strip_prefix("file://") {
                let mode =
                    string_operand(heap, interner, operands[1]).unwrap_or_else(|| "r".to_string());
                return open_file_connection(
                    heap,
                    interner,
                    path.to_string(),
                    mode,
                    "url",
                    caller_env,
                );
            }
            Err(EvalError::Condition("URL scheme unsupported".to_string()).into())
        }
        SYS_GETPID => {
            // The process id as a length-one integer exactly as GNU.
            Ok(heap.alloc(RObject::Integer(vec![system::process_id() as i32])))
        }
        OLSONNAMES => datetime::olsonnames_builtin(heap, interner),
        SYS_CHMOD => system::sys_chmod_builtin(heap, interner, args, caller_env),
        FILE_INFO => system::file_info_builtin(heap, interner, args, caller_env),
        SYS_GETLOCALE => system::sys_getlocale_builtin(heap, interner, args, caller_env),
        SYS_SETLOCALE => system::sys_setlocale_builtin(heap, interner, args, caller_env),
        SYS_INFO => system::sys_info_builtin(heap, interner),
        SYS_TIME => {
            // Current epoch seconds classed POSIXct/POSIXt exactly as GNU.
            let secs = web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            let result = heap.alloc(RObject::Real(vec![secs]));
            let class_obj = heap.alloc(RObject::String(vec![
                interner.intern_string("POSIXct"),
                interner.intern_string("POSIXt"),
            ]));
            copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
        }
        SYS_DATE => {
            // Current civil date as epoch days classed Date exactly as GNU
            // — the local zone reading exactly as the TZ lattice arranges.
            let secs = web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map(|d| d.as_secs() as f64)
                .unwrap_or(0.0);
            let offset = crate::strptime::tz_offset_at(&crate::strptime::session_zone(heap), secs);
            let days = ((secs + offset) / 86400.0).floor();
            let result = heap.alloc(RObject::Real(vec![days]));
            let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
            copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
        }
        SYS_WHICH => system::sys_which_builtin(heap, interner, args, caller_env),
        SYS_LOCALECONV => system::sys_localeconv_builtin(heap, interner),
        SYS_UMASK => system::sys_umask_builtin(heap, interner, args, caller_env),
        NORMALIZE_PATH => system::normalize_path_builtin(heap, interner, args, caller_env),
        FORMAT_DF => dataframe::format_df_builtin(heap, interner, args, caller_env),
        FORMAT_INFO => printing::format_info_builtin(heap, interner, args, caller_env),
        LIB_PATHS => packages::lib_paths_builtin(heap, interner, args, caller_env),
        FIND_PACKAGE => {
            // Scan each library root for <root>/<pkg>/DESCRIPTION exactly
            // as GNU's directory probe — the hit is the package root.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let pkg = string_operand(heap, interner, operands[0]).unwrap_or_default();
            if let Some(path) =
                packages::source_package_directory(heap, &pkg, &heap.packages.lib_paths)
            {
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&path)])));
            }
            Err(EvalError::Condition(format!("there is no package called '{}'", pkg)).into())
        }
        SYSTEM_FILE => packages::system_file_builtin(heap, interner, args, caller_env),
        LIST_FILES => system::list_files_builtin(heap, interner, args, caller_env),
        IS_LOADED => {
            // No dynloaded symbols exist in the pure-Rust runtime — FALSE
            // exactly as GNU for unknown libraries.
            Ok(heap.alloc(RObject::Logical(vec![0])))
        }
        L10N_INFO => {
            let native = heap.io.native_encoding;
            let codeset = native.codeset();
            let (mbcs, utf8, latin1) = match native {
                r_core::locale::NativeEncoding::Utf8 => (1, 1, 0),
                r_core::locale::NativeEncoding::Latin1 => (0, 0, 1),
                r_core::locale::NativeEncoding::Ascii => (0, 0, 0),
            };
            let entries: Vec<(&str, ValueId)> = vec![
                ("MBCS", heap.alloc(RObject::Logical(vec![mbcs]))),
                ("UTF-8", heap.alloc(RObject::Logical(vec![utf8]))),
                ("Latin-1", heap.alloc(RObject::Logical(vec![latin1]))),
                (
                    "codeset",
                    heap.alloc(RObject::String(vec![interner.intern_string(codeset)])),
                ),
            ];
            named_list(heap, interner, entries)
        }
        EXTSOFTVERSION => system::extsoftversion_builtin(heap, interner),
        FILE_APPEND => system::file_append_builtin(heap, interner, args, caller_env),
        FILE_LINK | FILE_SYMLINK => system::file_link_builtin(heap, interner, id, args, caller_env),
        SYS_READLINK => system::sys_readlink_builtin(heap, interner, args, caller_env),
        FILE_ACCESS => system::file_access_builtin(heap, interner, args, caller_env),
        DIR_EXISTS => system::dir_exists_builtin(heap, interner, args, caller_env),
        FILE_CREATE => system::file_create_builtin(heap, interner, args, caller_env),
        DATE_FN => datetime::date_builtin(heap, interner),
        CAPABILITIES => system::capabilities_builtin(heap, interner, args, caller_env),
        GETTEXT => {
            // Identity translation exactly — the .Internal arrangement
            // answering (domain, msg) exactly as GNU's primitive arranges,
            // the user-facing wrapper living in base.R.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            match heap.object(operands[1]).cloned() {
                Some(RObject::String(vals)) => Ok(heap.alloc(RObject::String(vals))),
                _ => {
                    let text = string_operand(heap, interner, operands[1]).unwrap_or_default();
                    Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
                }
            }
        }
        NGETTEXT => {
            let operands = eval_args(heap, interner, args, caller_env, 3)?;
            let n = match heap.object(operands[0]) {
                Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(1.0) as i64,
                Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                    vals.first().copied().unwrap_or(1) as i64
                }
                _ => 1,
            };
            let singular = string_operand(heap, interner, operands[1]).unwrap_or_default();
            let plural = string_operand(heap, interner, operands[2]).unwrap_or_default();
            let chosen = if n == 1 { singular } else { plural };
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&chosen)])))
        }
        BINDTEXTDOMAIN => system::bindtextdomain_builtin(heap, interner, args, caller_env),
        SAVE => save_primitive(heap, interner, args, caller_env),
        LOAD => load_primitive(heap, interner, args, caller_env),
        DATA_FN => data_primitive(heap, interner, args, caller_env),
        R_VERSION_FN => version_info(heap, interner),
        GET_RVERSION => {
            // GNU's numeric_version is a list of integer components —
            // typeof reports list exactly as the oracle pins.
            let component = heap.alloc(RObject::Integer(
                r_core::compatibility_target::COMPONENTS.to_vec(),
            ));
            Ok(heap.alloc(RObject::List(vec![component])))
        }
        CAPTURE_OUTPUT => connections::capture_output_builtin(heap, interner, args, caller_env),
        AS_POSIXCT => datetime::as_posixct_builtin(heap, interner, args, caller_env),
        PROC_TIME => system::proc_time_builtin(heap, interner),
        GETWD => {
            let _ = (args, caller_env);
            if heap.io.browser_files_enabled {
                let cwd = r_core::vfile::browser_getwd(heap);
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&cwd)])));
            }
            let cwd = if let Some(policy) = &heap.io.path_policy {
                policy.working_directory().to_owned()
            } else {
                std::env::current_dir()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| ".".to_string())
            };
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&cwd)])))
        }
        SETWD => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let target = string_operand(heap, interner, operands[0]).unwrap_or_default();
            if heap.io.browser_files_enabled {
                let cwd = r_core::vfile::browser_setwd(heap, &target)
                    .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&cwd)])));
            }
            if let Some(policy) = &mut heap.io.path_policy {
                let previous = policy
                    .set_working_directory(&target)
                    .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&previous)])));
            }
            system::require_host_process(heap)?;
            let previous = std::env::current_dir()
                .map_err(|_| EvalError::TypeError("cannot determine working directory"))?;
            std::env::set_current_dir(&target)
                .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
            Ok(heap.alloc(RObject::String(vec![
                interner.intern_string(&previous.to_string_lossy()),
            ])))
        }
        FORMATC => formatc_primitive(heap, interner, args, caller_env),
        PRETTYNUM => prettynum_primitive(heap, interner, args, caller_env),
        SYSTEM_TIME => system_time_primitive(heap, interner, args, caller_env),
        NS_GET => ns_get_primitive(heap, interner, args, caller_env, false),
        NS_GET3 => ns_get_primitive(heap, interner, args, caller_env, true),
        LIBRARY => library_primitive(heap, interner, args, caller_env, false),
        REQUIRE => library_primitive(heap, interner, args, caller_env, true),
        SERIALIZE => serialize_primitive(heap, interner, args, caller_env),
        UNSERIALIZE => unserialize_primitive(heap, interner, args, caller_env),
        RAWCONNECTION => rawconnection_primitive(heap, interner, args, caller_env),
        RAWCONNECTION_VALUE => rawconnectionvalue_primitive(heap, interner, args, caller_env),
        ASNAMESPACE => asnamespace_primitive(heap, interner, args, caller_env),
        RPORT_LOADNAMESPACE => rport_loadnamespace_primitive(heap, interner, args, caller_env),
        RPORT_PACKAGE_VERSION => packages::source_package_version(heap, interner, args, caller_env),
        RPORT_ATTACHNAMESPACE => rport_attachnamespace_primitive(heap, interner, args, caller_env),
        RPORT_LOADEDNAMESPACES => {
            rport_loadednamespaces_primitive(heap, interner, args, caller_env)
        }
        RPORT_ISNAMESPACELOADED => {
            rport_isnamespaceloaded_primitive(heap, interner, args, caller_env)
        }
        SAVE_RDS => save_rds_primitive(heap, interner, args, caller_env),
        READ_RDS => read_rds_primitive(heap, interner, args, caller_env),
        SYSTEM2 => system2_primitive(heap, interner, args, caller_env),
        SINK => sink_primitive(heap, interner, args, caller_env),
        SINK_NUMBER => connections::sink_number(heap, interner, args, caller_env),
        SOURCE => source_primitive(heap, interner, args, caller_env, false),
        SYS_SOURCE => source_primitive(heap, interner, args, caller_env, true),
        SCAN => scan_primitive(heap, interner, args, caller_env),
        PATH_EXPAND => path_expand_primitive(heap, interner, args, caller_env),
        PUSH_BACK_LENGTH => {
            connections::push_back_length_internal(heap, interner, args, caller_env)
        }
        DEPARSE1 => {
            let result = printing::deparse1_builtin(heap, interner, args, caller_env)?;
            serialization::maybe_warn_deparse_incomplete(heap, interner, args, caller_env)?;
            Ok(result)
        }
        DPUT => serialization::dput_builtin(heap, interner, args, caller_env),
        DGET => serialization::dget_builtin(heap, interner, args, caller_env),
        OPTIONS_FN => options_primitive(heap, interner, args, caller_env),
        GET_OPTION => options::get_option_builtin(heap, interner, args, caller_env),
        FORMAT => printing::format_builtin(heap, interner, args, caller_env),
        TEMPDIR => {
            let temp = system::temporary_directory(heap)
                .map_err(|_| EvalError::TypeError("cannot create temporary directory"))?;
            let text = interner.intern_string(&temp);
            Ok(heap.alloc(RObject::String(vec![text])))
        }
        PRINT => printing::print_builtin(heap, interner, args, caller_env),
        _ => {
            *handled = false;
            Ok(ValueId::NIL)
        }
    }
}
