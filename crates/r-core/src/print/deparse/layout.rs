use crate::eval::EvalError;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::object::RObject;

use super::context::{
    LAYOUT_ATOMIC_C, LAYOUT_BIN_DEC, LAYOUT_BIN_INC, LAYOUT_BIN_OP, LAYOUT_DEC,
    LAYOUT_FIRST_ELEMENT, LAYOUT_INC, LAYOUT_LITERAL, LAYOUT_NL, LAYOUT_NO_BREAK,
};

pub(super) fn layout_value(
    heap: &Heap,
    value: ValueId,
    flat: String,
    cutoff: usize,
) -> Result<String, EvalError> {
    // One quoted scalar cannot contain a layout boundary, even when
    // the literal alone exceeds width.cutoff. Reuse its admitted buffer.
    if flat.starts_with('"') && matches!(heap.object(value),Some(RObject::String(v)) if v.len()==1)
    {
        return Ok(flat);
    }
    deparse_wrap_cutoff(heap, flat, cutoff)
}

/// GNU's width.cutoff line breaking exactly as deparse.c arranges:
/// tokens accumulate until the line passes the cutoff — default 60
/// exactly as deparse's width.cutoff — then the next comma boundary
/// emits its space and breaks. Continuation lines carry no indent.
pub(super) fn deparse_wrap_cutoff(
    heap: &Heap,
    flat: String,
    cutoff: usize,
) -> Result<String, EvalError> {
    let has_markers = flat.contains([
        LAYOUT_INC,
        LAYOUT_DEC,
        LAYOUT_NL,
        LAYOUT_BIN_INC,
        LAYOUT_BIN_DEC,
        LAYOUT_ATOMIC_C,
        LAYOUT_BIN_OP,
        LAYOUT_NO_BREAK,
        LAYOUT_FIRST_ELEMENT,
        LAYOUT_LITERAL,
    ]);
    if flat.len() <= cutoff && !has_markers {
        return Ok(flat);
    }

    let mut width = 0usize;
    let mut in_string = false;
    let mut chars = flat.chars().peekable();
    // GNU's indentation state machine exactly as deparse.c arranges —
    // printtab2buff's four-space levels through the fourth, two spaces
    // per level beyond. The structural markers drive the same indent
    // counter the width-breaking shares, so a brace nested inside a
    // broken frame indents from the frame's level exactly as GNU's
    // single-pass layout arranges.
    fn indent_width(level: usize) -> usize {
        4 * level.min(4) + 2 * level.saturating_sub(4)
    }
    let mut indent_level = 0usize;
    // GNU's frame lattice exactly: vec2buff/args2buff increment the
    // indent once per frame on the first width break — the increment
    // sticking until the frame closes — while vector2buff's c()
    // construction breaks at the current indent without incrementing
    // and structure( attribute commas never break at all. Bare parens
    // and ordinary calls share the incrementing frame shape.
    #[derive(Clone, Copy, PartialEq)]
    enum Frame {
        Inc,
        CVec,
        Structure,
    }
    let mut paren_stack: Vec<(Frame, bool)> = Vec::new();
    // Lazy binary frames exactly as binop2buff arranges: the boolean arms
    // only at the first operator width break, contributing one indent level
    // until the frame closes without altering the expression's first line.
    let mut binary_stack: Vec<bool> = Vec::new();
    // The input, both layout stacks, and the growing output coexist.
    // Count structural tokens to reserve the stacks once. Iterate the
    // original UTF-8 directly, without a second Vec<char> of the input.
    let parens = flat.matches('(').count();
    let binaries = flat.matches(LAYOUT_BIN_INC).count();
    let fixed = flat
        .capacity()
        .saturating_add(parens.saturating_mul(size_of::<(Frame, bool)>()))
        .saturating_add(binaries.saturating_mul(size_of::<bool>()));
    heap.check_allocation(fixed.saturating_add(flat.len()), 1)?;
    let too_large = |_| EvalError::TypeError("allocation is too large");
    paren_stack.try_reserve_exact(parens).map_err(too_large)?;
    binary_stack
        .try_reserve_exact(binaries)
        .map_err(too_large)?;
    let mut out = String::new();
    out.try_reserve_exact(flat.len()).map_err(too_large)?;
    let reserve = |out: &mut String, more: usize| -> Result<(), EvalError> {
        let needed = out.len().saturating_add(more);
        if needed > out.capacity() {
            let available = heap
                .limits
                .memory_cap_bytes
                .unwrap_or(isize::MAX as usize)
                .saturating_sub(heap.payload_bytes())
                .saturating_sub(fixed);
            let next = needed.max(out.capacity().saturating_mul(2).min(available));
            heap.check_allocation(fixed.saturating_add(next), 1)?;
            out.try_reserve_exact(next - out.len()).map_err(too_large)?;
        }
        Ok(())
    };
    let mut binary_extra = 0usize;
    // GNU's lazy indentation exactly as printtab2buff arranges: writeline
    // ends the line but the indentation prints only when the next text
    // does — after whatever indent adjustments intervene — so a pending
    // flag defers the padding to the first real character of the line.
    let mut pending_indent = false;
    let mut atomic_c_next = false;
    let mut no_break_next = false;
    while let Some(c) = chars.next() {
        if !in_string && c == LAYOUT_FIRST_ELEMENT {
            // If indentation alone fills the line, another newline cannot
            // fit any content. Avoid quadratic output on deep list spines.
            if width > cutoff
                && indent_width(indent_level + binary_extra) < cutoff
                && chars.peek() != Some(&')')
                && let Some((Frame::Inc, broken)) = paren_stack.last_mut()
            {
                *broken = true;
                indent_level += 1;
                reserve(&mut out, 1)?;
                out.push('\n');
                width = 0;
                pending_indent = true;
            }
            continue;
        }
        if !in_string && c == LAYOUT_ATOMIC_C {
            atomic_c_next = true;
            continue;
        }
        if !in_string && c == LAYOUT_NO_BREAK {
            no_break_next = true;
            continue;
        }
        if !in_string && c == LAYOUT_BIN_OP {
            // deparse.c's PP_BINARY case writes the operator's trailing
            // space and only then consults the cutoff. The marker sits
            // before that space, so width == cutoff here is exactly the
            // post-space width > cutoff there.
            if width >= cutoff {
                if let Some(broken) = binary_stack.last_mut()
                    && !*broken
                {
                    *broken = true;
                    binary_extra += 1;
                }
                reserve(&mut out, 1)?;
                out.push(' ');
                chars.next_if_eq(&' ');
                reserve(&mut out, 1)?;
                out.push('\n');
                width = 0;
                pending_indent = true;
            }
            continue;
        }
        if !in_string && c == LAYOUT_INC {
            indent_level += 1;
            continue;
        }
        if !in_string && c == LAYOUT_DEC {
            indent_level = indent_level.saturating_sub(1);
            continue;
        }
        if !in_string && c == LAYOUT_BIN_INC {
            binary_stack.push(false);
            continue;
        }
        if !in_string && c == LAYOUT_BIN_DEC {
            if binary_stack.pop().unwrap_or(false) {
                binary_extra = binary_extra.saturating_sub(1);
            }
            continue;
        }
        if !in_string && (c == LAYOUT_NL || c == '\n') {
            reserve(&mut out, 1)?;
            out.push('\n');
            width = 0;
            pending_indent = true;
            continue;
        }
        if pending_indent {
            let padding = indent_width(indent_level + binary_extra);
            reserve(&mut out, padding)?;
            out.extend(std::iter::repeat_n(' ', padding));
            width = padding;
            pending_indent = false;
        }
        if c == LAYOUT_LITERAL
            && let Some(literal) = chars.next()
        {
            reserve(&mut out, literal.len_utf8())?;
            out.push(literal);
            width += literal.len_utf8();
            continue;
        }
        // A quoted escape is one literal unit. In particular, an
        // escaped quote cannot turn a later comma into a line break.
        if in_string
            && c == '\\'
            && let Some(escaped) = chars.next()
        {
            let bytes = 1 + escaped.len_utf8();
            reserve(&mut out, bytes)?;
            out.push(c);
            out.push(escaped);
            width += bytes;
            continue;
        }
        if c == '"' {
            in_string = !in_string;
        }
        if !in_string && c == '(' {
            let structure = out.strip_suffix("structure").is_some_and(|prefix| {
                !prefix.ends_with(|ch: char| ch.is_alphanumeric() || ch == '.' || ch == '_')
            });
            let frame = if atomic_c_next {
                Frame::CVec
            } else if no_break_next || structure {
                Frame::Structure
            } else {
                Frame::Inc
            };
            atomic_c_next = false;
            no_break_next = false;
            paren_stack.push((frame, false));
        } else if !in_string && c == ')' {
            // GNU's vec2buff writeline exactly: the length check fires
            // after every vector ELEMENT — including the last — so a
            // c() construction over the cutoff breaks before its closing
            // paren, the construction's remainder landing on the new
            // line at the frame's indent exactly as GNU's unincremented
            // writeline arranges.
            if width > cutoff
                && paren_stack
                    .last()
                    .is_some_and(|(frame, _)| *frame == Frame::CVec)
            {
                reserve(&mut out, 1)?;
                out.push('\n');
                // The closing paren itself is the first character on
                // the new line, so emit its padding before writing it.
                width = indent_width(indent_level + binary_extra);
                reserve(&mut out, width)?;
                out.extend(std::iter::repeat_n(' ', width));
            }
            if let Some((frame, broken)) = paren_stack.pop()
                && frame == Frame::Inc
                && broken
            {
                indent_level = indent_level.saturating_sub(1);
            }
        }
        reserve(&mut out, c.len_utf8())?;
        out.push(c);
        // GNU compares the encoded byte count against width.cutoff.
        width += c.len_utf8();
        if !in_string && c == ',' && width >= cutoff {
            let innermost = paren_stack.last().copied();
            if innermost.is_some_and(|(frame, _)| frame == Frame::Structure) {
                continue;
            }
            // The comma's trailing space writes before the break exactly
            // as GNU — the golden lines end in that space.
            if chars.next_if_eq(&' ').is_some() {
                reserve(&mut out, 1)?;
                out.push(' ');
            }
            if let Some((frame, broken)) = paren_stack.last_mut() {
                // GNU's linebreak exactly: the first break in a vec2buff
                // or args2buff frame raises the indent one level, the
                // level persisting until the frame closes; c() vectors
                // break at the current indent without raising it.
                if *frame == Frame::Inc && !*broken {
                    *broken = true;
                    indent_level += 1;
                }
            }
            reserve(&mut out, 1)?;
            out.push('\n');
            width = 0;
            pending_indent = true;
        }
    }
    Ok(out)
}
