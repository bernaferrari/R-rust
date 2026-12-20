//! Attribute, name, class, dimension, and vector-resize primitives.

mod attr;
mod class;
mod dim;
mod names;
mod resize;
#[cfg(test)]
mod tests;

pub use attr::{
    attr_assign_primitive, attr_primitive, attrib_getter, attrib_replacement,
    attributes_assign_primitive, attributes_primitive, remove_attrib, strip_attrib,
};
pub(super) use attr::{reorder_attributes, squote_joined};
pub(crate) use r_core::print::squote_marks;

pub use class::class_getter;
pub(super) use class::{data_class, dot_class2_builtin};

pub(super) use dim::tsp_assign_builtin;
pub use dim::{dim_assign_primitive, rowcolnames, rowcolnames_assign};

pub(super) use names::{install_tag, names_target_length, raw_names, setnames_builtin};
pub use names::{names_assign_core, names_assign_primitive, names_primitive};

pub use resize::{length_assign_primitive, resize_vector};
