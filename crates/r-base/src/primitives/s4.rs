//! S4 object markers, class registration, slots, `@` operators, and generic dispatch.

mod at_ops;
mod classes;
mod generic;
mod marker;
mod primitive_dispatch;
mod slots;

pub(super) use at_ops::{at_assign_builtin, at_op_builtin};
pub(super) use classes::{
    call_get_class, get_cached_class, new_from_definition, validobject_builtin,
};
pub use classes::{is_s4_primitive, new_s4_primitive, s4_inherits, setclass_primitive};
pub(super) use generic::{get_generic, next_method_call, standard_generic};
pub(super) use marker::{has_s4_marker, set_s4_object};
pub(super) use primitive_dispatch::{
    dispatch_group_primitive, dispatch_primitive, set_primitive_methods,
};
pub use r_core::attrib::s4_all_slots;
pub(super) use slots::assign_slot_attribute;
pub use slots::{s4_slot_get, s4_slot_set, slot_primitive, slotnames_primitive};
