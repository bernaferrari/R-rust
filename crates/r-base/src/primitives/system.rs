//! System, filesystem, environment, locale, and process primitives.

use super::*;

mod env_locale;
mod fs_meta;
mod fs_ops;
mod listing;
mod paths;
mod process;
mod runtime;
#[cfg(all(unix, not(target_os = "android")))]
mod unix_process;
mod unlink;

pub use paths::{path_expand_primitive, tempfile_primitive};
pub use process::{system_time_primitive, system2_primitive};

pub(super) use env_locale::{
    bindtextdomain_builtin, capabilities_builtin, extsoftversion_builtin, read_renviron_internal,
    sys_getenv_builtin, sys_getlocale_builtin, sys_info_builtin, sys_localeconv_builtin,
    sys_setenv_builtin, sys_setlocale_builtin, system_timezone_name,
};
pub(super) use fs_meta::{
    file_access_builtin, file_info_builtin, set_file_time, sys_chmod_builtin, sys_readlink_builtin,
    sys_umask_builtin, sys_which_builtin,
};
pub(super) use fs_ops::{
    dir_create_builtin, dir_exists_builtin, directory_exists, file_append_builtin,
    file_create_builtin, file_link_builtin, file_reason, list_dirs_builtin, list_files_builtin,
    unlink_builtin, virtual_dir_exists,
};
pub(super) use paths::{
    expanded_paths, normalize_path_builtin, path_component, sys_glob_internal, temporary_directory,
};
pub(super) use process::{
    child_command, detect_cores_internal, proc_time_builtin, process_id, quit_builtin,
    require_host_process, sys_sleep_internal, system_builtin,
};
pub(super) use runtime::{
    debug_on_off_internal, mem_max_size_internal, next_rng_stream_internal, readline_internal,
    set_time_limit_internal,
};
