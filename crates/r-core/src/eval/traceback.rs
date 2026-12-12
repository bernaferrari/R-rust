//! Snapshot the live R context chain while it is still on the stack.
//! The concise traceback reads outer-to-inner names, while .Traceback
//! reads the corresponding calls in reverse. Both share one allocation.
use crate::{
    eval::EvalError,
    heap::{DiagnosticCharge, Heap},
    id::ValueId,
    intern::{SymId, SymbolInterner},
    object::RObject,
};

#[derive(Clone, Copy, Debug)]
enum Head {
    Symbol(SymId),
    Anonymous,
}

/// A native wrapper may supply a name without a call, or a call (such
/// as stop) whose name is suppressed in the concise diagnostic.
#[derive(Clone, Copy, Debug)]
pub struct TraceFrame {
    name: Option<Head>,
    call: ValueId,
    srcref: ValueId,
}

impl TraceFrame {
    pub fn named(name: SymId, call: ValueId) -> Self {
        Self {
            name: Some(Head::Symbol(name)),
            call,
            srcref: ValueId::NIL,
        }
    }

    pub fn from_call(
        heap: &Heap,
        names: &SymbolInterner,
        call: ValueId,
        srcref: ValueId,
    ) -> Option<Self> {
        if call == ValueId::NIL {
            return None;
        }
        let name = match heap.object(call) {
            Some(RObject::Language { car, .. }) => match heap.object(*car) {
                Some(RObject::Closure { .. } | RObject::Language { .. }) => Some(Head::Anonymous),
                Some(RObject::Symbol { name, .. }) => {
                    let text = names.symbol_name(*name);
                    if text.starts_with(".rbg_") || text.starts_with(".rport") {
                        return None;
                    }
                    (!matches!(
                        text,
                        "stop" | "warning" | "suppressWarnings" | ".signalSimpleWarning"
                    ))
                    .then_some(Head::Symbol(*name))
                }
                _ => None,
            },
            _ => None,
        };
        Some(Self { name, call, srcref })
    }
}

#[derive(Debug, Default)]
pub struct ErrorTraceback {
    frames: Vec<TraceFrame>,
    _charge: Option<DiagnosticCharge>,
    denied: bool,
}

impl ErrorTraceback {
    pub fn denied(&self) -> bool {
        self.denied
    }

    pub fn names<'a>(
        &'a self,
        names: &'a SymbolInterner,
    ) -> impl DoubleEndedIterator<Item = &'a str> + Clone {
        self.frames
            .iter()
            .filter_map(move |frame| match frame.name? {
                Head::Anonymous => Some("<Anonymous>"),
                Head::Symbol(id) => Some(names.symbol_name(id)),
            })
    }

    pub fn calls(&self) -> impl Iterator<Item = (ValueId, ValueId)> + '_ {
        self.frames
            .iter()
            .rev()
            .filter(|frame| frame.call != ValueId::NIL)
            .map(|frame| (frame.call, frame.srcref))
    }

    fn active<'a>(
        heap: &'a Heap,
        names: &'a SymbolInterner,
    ) -> impl Iterator<Item = TraceFrame> + 'a {
        heap.eval
            .contexts
            .iter()
            .filter_map(move |ctx| TraceFrame::from_call(heap, names, ctx.call, ctx.srcref))
    }

    fn capture(
        heap: &mut Heap,
        names: &SymbolInterner,
        extra: &[TraceFrame],
    ) -> Result<Self, EvalError> {
        let count = Self::active(heap, names)
            .count()
            .checked_add(extra.len())
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        if count == 0 {
            return Ok(Self::default());
        }
        heap.check_allocation(count, size_of::<TraceFrame>())?;
        let mut frames = Vec::<TraceFrame>::new();
        frames
            .try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        let charge = heap.reserve_diagnostic(frames.capacity() * size_of::<TraceFrame>())?;
        frames.extend(Self::active(heap, names));
        frames.extend_from_slice(extra);
        Ok(Self {
            frames,
            _charge: Some(charge),
            denied: false,
        })
    }
}

pub fn set_error_call(heap: &mut Heap, interner: &SymbolInterner, call: ValueId) {
    set_error_call_with_frames(heap, interner, call, &[]);
}

/// The original error still reaches its handlers if the optional
/// snapshot cannot fit. Uncaught rendering uses the static memory error.
pub fn set_error_call_with_frames(
    heap: &mut Heap,
    interner: &SymbolInterner,
    call: ValueId,
    extra: &[TraceFrame],
) {
    if call == ValueId::NIL {
        return;
    }
    heap.conditions.error_call = call;
    heap.conditions.error_before_entry = false;
    heap.conditions.error_traceback = ErrorTraceback::default();
    heap.conditions.error_traceback = ErrorTraceback::capture(heap, interner, extra)
        .unwrap_or_else(|_| ErrorTraceback {
            denied: true,
            ..ErrorTraceback::default()
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::{RootSet, collect};
    use crate::roots::{RootStack, RootTable};

    #[test]
    fn snapshot_has_one_original_owner_across_collection_replacement_and_denial() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let label = "a".repeat(4096);
        let symbol = names.intern_symbol(&label);
        let call = heap.alloc(RObject::Integer(vec![1]));
        let frames = [
            TraceFrame::named(symbol, call),
            TraceFrame::named(symbol, ValueId::NIL),
        ];
        let bytes = std::mem::size_of_val(&frames);
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + bytes - 1);
        set_error_call_with_frames(&mut heap, &names, ValueId::NO_CALL, &frames);
        assert!(heap.conditions.error_traceback.denied());
        assert_eq!(heap.payload_bytes(), base);
        heap.limits.memory_cap_bytes = Some(base + bytes);
        for _ in 0..2 {
            set_error_call_with_frames(&mut heap, &names, ValueId::NO_CALL, &frames);
            assert!(!heap.conditions.error_traceback.denied());
            assert!(
                heap.conditions
                    .error_traceback
                    .names(&names)
                    .eq([label.as_str(), label.as_str()])
            );
            assert!(
                heap.conditions
                    .error_traceback
                    .calls()
                    .eq([(call, ValueId::NIL)])
            );
            assert_eq!(heap.payload_bytes(), base + bytes);
        }
        collect(
            &mut heap,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: &[],
            },
        );
        assert!(heap.object(call).is_some());
        let held = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(0);
        let trace = std::mem::take(&mut heap.conditions.error_traceback);
        let owner = std::mem::take(&mut heap);
        let other = heap.payload_bytes();
        drop(trace);
        assert_eq!(owner.payload_bytes(), held - bytes);
        assert_eq!(heap.payload_bytes(), other);
        assert!(!owner.limits.memory_cap_tripped);
    }
}
