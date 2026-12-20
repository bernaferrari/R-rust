//! S3 and group-generic method dispatch facade.

mod graphics;
mod group;
mod methods;
mod next_method;
mod probe;
mod s3_lookup;
mod use_method;

pub use graphics::{boxplot_generic, lines_generic, plot_generic, points_generic};
pub use group::{bind_ops_generic, ops_generic_name};
pub(super) use group::{eval_ops_method_call, group_method, group_method_keyed};
pub(super) use methods::methods_builtin;
pub use next_method::nextmethod_primitive;
pub use probe::{dispatch_or_eval_probe, try_method_dispatch, try_method_dispatch_evaluated};
pub(super) use probe::{probe_internal_methods, probe_primitive_methods};
pub(super) use s3_lookup::{
    apply_primitive_method, attribute_native_method_error, dispatch_classes,
    lookup_method_function_in_chain, original_method, resolve_s3_method, s3_apply_args,
    s3_apply_args_named,
};
pub use s3_lookup::{class_vector, first_frame_value, implicit_class_vector, s3_apply};
pub use use_method::usemethod_primitive;
