//! Attributes, classes, type predicates, coercions, S3/S4 dispatch, and character encoding.

use super::super::arithmetic::{self, is_na_primitive};
use super::super::attributes::{
    attr_assign_primitive, attr_primitive, attrib_getter, attrib_replacement,
    attributes_assign_primitive, attributes_primitive, class_getter, dim_assign_primitive,
    names_assign_primitive, names_primitive, rowcolnames, rowcolnames_assign, strip_attrib,
};
use super::super::coercion::{coerce_character, coerce_integer, coerce_logical};
use super::super::dataframe::{as_data_frame_primitive, data_frame_shape};
use super::super::dispatch::{
    class_vector, dispatch_or_eval_probe, nextmethod_primitive, usemethod_primitive,
};
use super::super::factor::{
    class_contains, factor_primitive, levels_assign_primitive, refactor_dropping_unused,
};
use super::super::matrix::{as_matrix_primitive, is_matrix_primitive};
use super::super::printing::coerce_s3_method;
use super::super::s4::{
    is_s4_primitive, new_s4_primitive, setclass_primitive, slot_primitive, slotnames_primitive,
};
use super::super::strings::{
    encoding_assign_primitive, encoding_primitive, gnu_boolean_scalar, inttoutf8_primitive,
    utf8toint_primitive, validutf8_primitive,
};
use super::super::types::is_factor;
use super::super::{attributes, coercion, dataframe, dispatch, native_encoding, s4, types};
use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_args, raw_args, string_operand};
use r_core::primitive_ids::{
    AS_CHARACTER, AS_COMPLEX, AS_DATA_FRAME, AS_FACTOR, AS_INTEGER, AS_LIST, AS_LOGICAL, AS_MATRIX,
    AS_NUMERIC, AS_ORDERED, AS_RAW, AS_VECTOR, AT_ASSIGN, AT_OP, ATTR, ATTR_ASSIGN, ATTRIBUTES,
    ATTRIBUTES_ASSIGN, CACHE_CLASS, CLASS, CLASS_ASSIGN, COLNAMES, COLNAMES_ASSIGN, COMMENT_ASSIGN,
    COMMENT_FN, DIM, DIM_ASSIGN, DIMNAMES, DIMNAMES_ASSIGN, DOT_CLASS2, ENC2NATIVE, ENC2UTF8,
    ENCODING_ASSIGN, ENCODING_FN, IDENTICAL, INHERITS, INTTOUTF8, IS_ARRAY, IS_CALL,
    IS_CHARACTER_FN, IS_COMPLEX, IS_DATA_FRAME, IS_DOUBLE_FN, IS_ENVIRONMENT, IS_FACTOR, IS_FINITE,
    IS_FUNCTION, IS_GENERIC, IS_INFINITE, IS_INTEGER_FN, IS_LIST, IS_LOGICAL_FN, IS_MATRIX,
    IS_METHODS_DISPATCH_ON, IS_NA, IS_NAN, IS_NULL, IS_NUMERIC_FN, IS_OBJECT, IS_ORDERED,
    IS_PRIMITIVE, IS_RAW, IS_S4, IS_S4_TEST, IS_TRUE, IS_VECTOR, LEVELS, LEVELS_ASSIGN, METHODS,
    MODE_FN, NAMES, NAMES_ASSIGN, NEW_S4, NEXTMETHOD, OLDCLASS, OLDCLASS_ASSIGN, PrimitiveId,
    ROW_NAMES, ROW_NAMES_SET, ROWNAMES, ROWNAMES_ASSIGN, SETCLASS, SETNAMES, SLOT, SLOTNAMES,
    STANDARDGENERIC, STORAGE_MODE, STORAGE_MODE_ASSIGN, TOSTRING, TSP, TSP_ASSIGN, TYPEOF, UNCLASS,
    UNNAME, USEMETHOD, UTF8TOINT, VALIDENC, VALIDOBJECT, VALIDUTF8,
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
        NAMES => names_primitive(heap, interner, args, caller_env),
        NAMES_ASSIGN => names_assign_primitive(heap, interner, args, caller_env),
        IS_NA => {
            // GNU's DispatchOrEval internal-generic lattice exactly —
            // the class probe shares one promise cache with the primitive
            // fallback, so a side-effecting argument evaluates exactly once.
            let probe = dispatch_or_eval_probe(heap, interner, "is.na", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            let result = is_na_primitive(heap, interner, operands[0], caller_env)?;
            // GNU's attribute propagation exactly — names and dimensions
            // ride the logical result untouched, class never crossing.
            let mut result = result;
            for attr_name in ["dim", "dimnames", "names"] {
                if let Some(av) = get_attrib(heap, interner, operands[0], attr_name) {
                    result = copy_with_attrib(heap, interner, result, attr_name, av)
                        .map_err(RSignal::from)?;
                }
            }
            Ok(result)
        }
        TYPEOF => types::typeof_builtin(heap, interner, args, caller_env),
        AS_LOGICAL => {
            // do_asatomic is internally generic: DispatchOrEval probes
            // as.logical.<class> before the primitive coercion, sharing the
            // first promise so methodless coercions still evaluate exactly
            // once. User methods return verbatim; only the primitive
            // fallback strips attributes through ascommon/CLEAR_ATTRIB.
            let probe = dispatch_or_eval_probe(heap, interner, "as.logical", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_LOGICAL,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "logical") {
                return result;
            }
            coerce_logical(heap, interner, operands[0])
        }
        ATTR => attr_primitive(heap, interner, args, caller_env),
        ATTR_ASSIGN => attr_assign_primitive(heap, interner, args, caller_env),
        ATTRIBUTES => attributes_primitive(heap, interner, args, caller_env),
        ATTRIBUTES_ASSIGN => attributes_assign_primitive(heap, interner, args, caller_env),
        IS_NULL => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = operands[0] == ValueId::NIL
                || matches!(heap.object(operands[0]), Some(RObject::Nil));
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        LEVELS => attrib_getter(heap, interner, args, caller_env, "levels"),
        LEVELS_ASSIGN => levels_assign_primitive(heap, interner, args, caller_env),
        UNCLASS => {
            let (count, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
            let (1, Some(value)) = (count, first) else {
                return Err(EvalError::Condition(format!(
                    "{count} arguments passed to 'unclass' which requires 1"
                ))
                .into());
            };
            if get_attrib(heap, interner, value, "class").is_none() {
                return Ok(value);
            }
            match heap.object(value) {
                Some(RObject::Environment { .. }) => {
                    Err(EvalError::TypeError("cannot unclass an environment").into())
                }
                Some(RObject::External(_)) => {
                    Err(EvalError::TypeError("cannot unclass an external pointer").into())
                }
                _ => copy_with_attrib(heap, interner, value, "class", ValueId::NIL)
                    .map_err(RSignal::from),
            }
        }
        AS_INTEGER => {
            // do_asatomic is internally generic exactly as as.logical and
            // as.double: the shared first promise probes as.integer.<class>
            // before the primitive coercion fallback.
            let probe = dispatch_or_eval_probe(heap, interner, "as.integer", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_INTEGER,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "integer") {
                return result;
            }
            coerce_integer(heap, interner, operands[0], caller_env)
        }
        AS_NUMERIC => {
            // GNU's internal generic forwards the complete call lattice —
            // as.double.difftime's units argument is semantic, not a
            // coercion-primitive extra to discard. DispatchOrEval shares
            // the first forcing between the class probe and the primitive
            // fallback exactly as promiseArgs arranges: methodless calls
            // must not evaluate a side-effecting expression twice.
            let probe = dispatch_or_eval_probe(heap, interner, "as.double", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_NUMERIC,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(dispatched) =
                coerce_s3_method(heap, interner, "as.double", operands[0], caller_env)
            {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "double") {
                return result;
            }
            coercion::coerce_double(heap, interner, operands[0], Some(caller_env))
        }
        SETCLASS => setclass_primitive(heap, interner, args, caller_env),
        NEW_S4 => new_s4_primitive(heap, interner, args, caller_env),
        IS_S4 => is_s4_primitive(heap, interner, args, caller_env),
        SLOT => slot_primitive(heap, interner, args, caller_env),
        SLOTNAMES => slotnames_primitive(heap, interner, args, caller_env),
        VALIDOBJECT => s4::validobject_builtin(heap, interner, args, caller_env),
        UNNAME => {
            // unname strips names and dimnames exactly as GNU — structural
            // metadata such as dim, class, and row.names stays untouched.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let unnamed = strip_attrib(heap, interner, operands[0], "names")?;
            strip_attrib(heap, interner, unnamed, "dimnames")
        }
        DIM_ASSIGN => dim_assign_primitive(heap, interner, args, caller_env),
        AT_OP => s4::at_op_builtin(heap, interner, args, caller_env),
        AT_ASSIGN => s4::at_assign_builtin(heap, interner, args, caller_env),
        ENC2NATIVE | ENC2UTF8 => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            native_encoding::convert(heap, interner, operands[0], id == ENC2UTF8)
        }
        AS_FACTOR => {
            // Identity on factors exactly as GNU — anything else factors
            // with the default sorted level set.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            if is_factor(heap, interner, operands[0]) {
                return Ok(operands[0]);
            }
            factor_primitive(heap, interner, args, caller_env)
        }
        AS_ORDERED => {
            // GNU's re-factorization rule: character input levels sort;
            // factor input keeps the original level ORDER but drops
            // levels absent from the data.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let factored = if is_factor(heap, interner, operands[0]) {
                refactor_dropping_unused(heap, interner, operands[0])?
            } else {
                factor_primitive(heap, interner, args, caller_env)?
            };
            let ordered = interner.intern_string("ordered");
            let factor_s = interner.intern_string("factor");
            let class_obj = heap.alloc(RObject::String(vec![ordered, factor_s]));
            copy_with_attrib(heap, interner, factored, "class", class_obj).map_err(RSignal::from)
        }
        DOT_CLASS2 => attributes::dot_class2_builtin(heap, interner, args, caller_env),
        COMMENT_FN => {
            // NULL when absent exactly as GNU's attribute query.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            match get_attrib(heap, interner, operands[0], "comment") {
                Some(c) => Ok(c),
                None => Ok(ValueId::NIL),
            }
        }
        COMMENT_ASSIGN => {
            // attr assignment shaped as a replacement function exactly as
            // the generic dispatch desugars it.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            copy_with_attrib(heap, interner, operands[0], "comment", operands[1])
                .map_err(RSignal::from)
        }
        OLDCLASS => {
            // GNU's oldClass reads the explicit attribute only — no
            // implicit class fallback exactly as documented.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            match get_attrib(heap, interner, operands[0], "class") {
                Some(v) => Ok(v),
                None => Ok(ValueId::NIL),
            }
        }
        OLDCLASS_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "\0oldClass"),
        IS_OBJECT => {
            // GNU: object-ness is exactly the presence of a class attribute.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let present = get_attrib(heap, interner, operands[0], "class").is_some();
            Ok(heap.alloc(RObject::Logical(vec![present as i32])))
        }
        IS_S4_TEST => {
            // GNU's isS4 reads only the object-level S4 bit (IS_S4_OBJECT).
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is_s4 = s4::has_s4_marker(heap, interner, operands[0]);
            Ok(heap.alloc(RObject::Logical(vec![is_s4 as i32])))
        }
        IS_FUNCTION => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = matches!(
                heap.object(operands[0]),
                Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
            );
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        METHODS => dispatch::methods_builtin(heap, interner, args, caller_env),
        IS_FINITE | IS_INFINITE | IS_NAN => {
            arithmetic::is_finite_builtin(heap, interner, id, args, caller_env)
        }
        IS_VECTOR => types::is_vector_builtin(heap, interner, args, caller_env),
        IS_DATA_FRAME => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = class_vector(heap, interner, operands[0])
                .iter()
                .any(|c| c == "data.frame");
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        STANDARDGENERIC => s4::standard_generic(heap, interner, args, caller_env),
        AS_LIST => coercion::as_list_builtin(heap, interner, args, caller_env),
        STORAGE_MODE_ASSIGN => types::storage_mode_assign_builtin(heap, interner, args, caller_env),
        USEMETHOD => usemethod_primitive(heap, interner, args, caller_env),
        NEXTMETHOD => nextmethod_primitive(heap, interner, args, caller_env),
        IS_ORDERED => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = class_contains(heap, interner, operands[0], "ordered");
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        IS_FACTOR => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = is_factor(heap, interner, operands[0]);
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        IS_TRUE => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = matches!(
                heap.object(operands[0]),
                Some(RObject::Logical(vals)) if vals.len() == 1 && vals[0] == 1
            );
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        IS_PRIMITIVE => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            // rport implements many base closures as primitive ids for
            // evaluation efficiency. GNU's user-visible is.primitive
            // classification follows the oracle's baseenv table, not the
            // implementation object tag.
            let is = match heap.object(operands[0]) {
                Some(RObject::Primitive(id)) => id.is_gnu_primitive(),
                _ => false,
            };
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        AS_VECTOR => coercion::as_vector_builtin(heap, interner, args, caller_env),
        AS_CHARACTER => {
            let probe = dispatch::probe_primitive_methods(
                heap,
                interner,
                "as.character",
                args,
                caller_env,
                Some(AS_CHARACTER),
            )?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) =
                coerce_s3_method(heap, interner, "as.character", operands[0], caller_env)
            {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "character") {
                return result;
            }
            match heap.object(operands[0]) {
                Some(RObject::Closure { .. }) => Err(EvalError::TypeError(
                    "cannot coerce type 'closure' to vector of type 'character'",
                )
                .into()),
                Some(RObject::Environment { .. }) => Err(EvalError::TypeError(
                    "cannot coerce type 'environment' to vector of type 'character'",
                )
                .into()),
                _ => coerce_character(heap, interner, operands[0]),
            }
        }
        TSP => attrib_getter(heap, interner, args, caller_env, "tsp"),
        TSP_ASSIGN => attributes::tsp_assign_builtin(heap, interner, args, caller_env),
        SETNAMES => attributes::setnames_builtin(heap, interner, args, caller_env),
        IDENTICAL => types::identical_builtin(heap, interner, args, caller_env),
        TOSTRING => {
            // Comma-space collapse of the character coercion — width
            // truncation sits outside the slice.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let coerced = coerce_character(heap, interner, operands[0])?;
            let text = string_vec(heap, interner, coerced);
            let joined = text.join(", ");
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&joined)])))
        }
        ROW_NAMES => dataframe::row_names_builtin(heap, interner, args, caller_env),
        ROW_NAMES_SET => dataframe::row_names_set_builtin(heap, interner, args, caller_env),
        IS_CALL => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = matches!(heap.object(operands[0]), Some(RObject::Language { .. }));
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        IS_ENVIRONMENT => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = operands[0] == ValueId::EMPTY_ENV
                || matches!(heap.object(operands[0]), Some(RObject::Environment { .. }));
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        IS_MATRIX => is_matrix_primitive(heap, interner, args, caller_env),
        AS_MATRIX => as_matrix_primitive(heap, interner, args, caller_env),
        UTF8TOINT => utf8toint_primitive(heap, interner, args, caller_env),
        INTTOUTF8 => inttoutf8_primitive(heap, interner, args, caller_env),
        VALIDUTF8 => validutf8_primitive(heap, interner, args, caller_env, false),
        VALIDENC => validutf8_primitive(heap, interner, args, caller_env, true),
        ENCODING_FN => encoding_primitive(heap, interner, args, caller_env),
        ENCODING_ASSIGN => encoding_assign_primitive(heap, interner, args, caller_env),
        AS_DATA_FRAME => as_data_frame_primitive(heap, interner, args, caller_env),
        CACHE_CLASS => {
            // GNU's cache_class: store extendsForS3(classDef) for S3 UseMethod
            // and .class2 dispatch on S4 instances, returning the second arg.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            if let Some(class_name) = string_operand(heap, interner, operands[0]) {
                if operands[1] == ValueId::NIL {
                    heap.eval.s4_s3_extends.remove(&class_name);
                } else {
                    let extends = string_vec(heap, interner, operands[1]);
                    if !extends.is_empty() {
                        heap.eval.s4_s3_extends.insert(class_name, extends);
                    }
                }
            }
            Ok(operands[1])
        }
        AS_COMPLEX => {
            let probe = dispatch_or_eval_probe(heap, interner, "as.complex", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_COMPLEX,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "complex") {
                return result;
            }
            coercion::coerce_complex(heap, interner, operands[0], caller_env)
        }
        IS_COMPLEX => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = matches!(heap.object(operands[0]), Some(RObject::Complex(_)));
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        IS_RAW => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = matches!(heap.object(operands[0]), Some(RObject::Raw(_)));
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        AS_RAW => coercion::as_raw_builtin(heap, interner, args, caller_env),
        MODE_FN | STORAGE_MODE => types::mode_builtin(heap, interner, id, args, caller_env),
        IS_GENERIC => {
            // No S4 generic can exist in the runtime yet — setGeneric and
            // the methods metadata machinery are unimplemented — so the
            // honest answer for every object is FALSE exactly as GNU
            // answers for non-generics. When generic registration lands
            // this upgrades to inspect the methods metadata. GNU places
            // isGeneric in the methods namespace; the pure world's base
            // placement is invisible to search-path lookup but visible
            // to methods:: qualification — the documented placement gap.
            let _ = eval_args(heap, interner, args, caller_env, 1)?;
            Ok(heap.alloc(RObject::Logical(vec![0])))
        }
        IS_METHODS_DISPATCH_ON => {
            // GNU's methods-dispatch switch answers the prior state and
            // updates only when onOff is non-NULL.
            let raw = raw_args(heap, args);
            let value = if let Some(expr) = raw.first().copied() {
                let evaluated = eval(heap, interner, expr, caller_env)?;
                force_if_promise(heap, interner, evaluated)?
            } else {
                ValueId::NIL
            };
            let prior = !heap.eval.methods_dispatch_disabled;
            if value != ValueId::NIL {
                heap.eval.methods_dispatch_disabled = !gnu_boolean_scalar(heap, interner, value)?;
            }
            Ok(heap.alloc(RObject::Logical(vec![i32::from(prior)])))
        }
        IS_NUMERIC_FN | IS_INTEGER_FN | IS_DOUBLE_FN | IS_LOGICAL_FN | IS_CHARACTER_FN => {
            types::is_numeric_builtin(heap, interner, id, args, caller_env)
        }
        INHERITS => types::inherits_builtin(heap, interner, args, caller_env),
        IS_ARRAY => {
            let probe = dispatch_or_eval_probe(heap, interner, "is.array", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            let is = get_attrib(heap, interner, operands[0], "dim").is_some();
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        IS_LIST => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = !heap.is_dots(operands[0])
                && matches!(
                    heap.object(operands[0]),
                    Some(RObject::List(_) | RObject::Pairlist { .. })
                );
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        DIMNAMES => attrib_getter(heap, interner, args, caller_env, "dimnames"),
        DIMNAMES_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "dimnames"),
        CLASS => class_getter(heap, interner, args, caller_env),
        CLASS_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "class"),
        ROWNAMES => rowcolnames(heap, interner, args, caller_env, true),
        ROWNAMES_ASSIGN => rowcolnames_assign(heap, interner, args, caller_env, true),
        COLNAMES => rowcolnames(heap, interner, args, caller_env, false),
        COLNAMES_ASSIGN => rowcolnames_assign(heap, interner, args, caller_env, false),
        DIM => {
            let probe = dispatch_or_eval_probe(heap, interner, "dim", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                DIM,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            // data.frames synthesize dim from the column shape exactly as
            // GNU's implicit dims.
            if let Some((nr, nc)) = data_frame_shape(heap, interner, operands[0]) {
                return Ok(heap.alloc(RObject::Integer(vec![nr as i32, nc as i32])));
            }
            match get_attrib(heap, interner, operands[0], "dim") {
                Some(dim) => Ok(dim),
                None => Ok(ValueId::NIL),
            }
        }
        _ => {
            *handled = false;
            Ok(ValueId::NIL)
        }
    }
}
