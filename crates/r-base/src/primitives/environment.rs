//! Environment, binding, search-path, and `$`/`$<-` extraction primitives.

mod bindings;
mod dollar;
mod lifecycle;
mod lookup;
mod search_path;

pub use bindings::{assign_primitive, invoke_active_write, read_binding, reg_finalizer_builtin};
pub(super) use bindings::{
    binding_query, extracted_binding, lock_binding_builtin, lock_environment_builtin,
    make_active_binding_builtin, rm_builtin,
};

pub use dollar::{dollar_assign_primitive, dollar_primitive};

pub(crate) use lifecycle::environment_name_of;
pub use lifecycle::parent_env_set;
pub(super) use lifecycle::{
    environment_assign_builtin, environment_builtin, environment_name_builtin,
    import_into_env_internal, new_env_builtin, parent_env_builtin,
};

pub(super) use lookup::{Lookup, env2list_builtin, lookup_variable, ls_builtin};
pub use lookup::{find_primitive, ls_primitive};

pub(super) use search_path::{
    as_environment_builtin, attach_builtin, bind_list_to_env, detach_builtin, pos_to_env_builtin,
    unlink_environment,
};
pub use search_path::{enclosure_chain, env_search_name, search_path_names};
