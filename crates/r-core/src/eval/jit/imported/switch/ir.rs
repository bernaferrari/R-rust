//! Decoded IR types and address layout for GNU v12 bytecode blocks.
use super::super::super::{SymId, ids};
use super::super::{Decode, ValueId, Word};

#[derive(Debug, Clone, Copy)]
pub(super) struct ClosureSpec {
    pub(super) formals: ValueId,
    pub(super) code: ValueId,
    pub(super) body: ValueId,
    pub(super) srcref: ValueId,
}

#[derive(Debug)]
pub(super) struct SwitchSpec {
    pub(super) source: ValueId,
    pub(super) names: ValueId,
    pub(super) char_offsets: Option<Box<[usize]>>,
    pub(super) num_offsets: Box<[usize]>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum FunLookup {
    Lexical(SymId),
    Global(SymId),
    Builtin(SymId),
    Internal(ValueId),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PromSpec {
    Variable(ValueId),
    Literal { source: ValueId, value: ValueId },
    Bytecode(ValueId),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Step {
    Nop,
    Get(SymId),
    GetMissOk(SymId),
    Load(ValueId),
    Logical(bool),
    PrintValue,
    DotsErr,
    Unary(ids::PrimitiveId, ValueId, ValueId),
    Predicate(ids::PrimitiveId),
    Binary(ids::PrimitiveId, ValueId, [ValueId; 2]),
    MakeClosure(usize),
    Set(ValueId),
    SetSuper(ValueId),
    Pop,
    Dup,
    Swap,
    Dup2nd,
    Invisible,
    Visible,
    Jump(usize),
    Branch(ValueId, usize),
    Switch(usize),
    And1st(ValueId, usize),
    And2nd(ValueId),
    Or1st(ValueId, usize),
    Or2nd(ValueId),
    BaseGuard(ValueId, SymId, usize),
    StartLoopCntxt(bool, usize),
    EndLoopCntxt(bool),
    DoLoopNext,
    DoLoopBreak,
    StartFor(ValueId, ValueId, usize),
    AdvanceFor(usize),
    EndFor,
    SetLoopVal,
    // Call-frame instructions
    PushFun(FunLookup),
    CheckFun,
    MakeProm(PromSpec),
    DoMissing,
    SetTag(ValueId),
    DoDots,
    PushArg,
    PushConstArg(ValueId),
    PushNullArg,
    PushBoolArg(bool),
    Call(ValueId, ValueId), // (source, source_cdr)
    CallBuiltin(ValueId),
    CallSpecial(ValueId),
    SetterCall(ValueId),
    GetterCall(ValueId),
    DotCall(ValueId, usize),
    // Subsetting, subassignment, dollar, and complex assignment
    StartAssign(SymId, bool), // (sym, is_super)
    EndAssign(ValueId, bool), // (sym_value, is_super)
    StartSubset(ids::PrimitiveId, ValueId, usize),
    DfltSubset,
    StartSubassign(ids::PrimitiveId, ValueId, usize),
    DfltSubassign,
    StartSubsetN(ids::PrimitiveId, ValueId, usize),
    SubsetN(ids::PrimitiveId, ValueId, usize),
    StartSubassignN(ids::PrimitiveId, ValueId, usize),
    SubassignN(ids::PrimitiveId, ValueId, usize),
    Dollar(ValueId, ValueId),
    DollarGets(ValueId, ValueId),
    // Loop fragment exits and returns
    Next,
    Break,
    LoopReturn,
    Return,
    ReturnJmp,
}

#[derive(Debug)]
pub(in crate::eval::jit) struct Block {
    pub(super) steps: Box<[Option<(Step, usize)>]>,
    pub(super) closures: Box<[ClosureSpec]>,
    pub(super) switches: Box<[SwitchSpec]>,
}

// GNU targets are absolute word offsets. Only the structured loop decoder
// can designate the two external destinations that re-enter its controller.
// Full programs (`Layout::Program`) verify arbitrary structured CFGs
// including nested loops, switches, and call frames to a fixed point.
#[derive(Clone, Copy)]
pub(in crate::eval::jit::imported) enum Layout {
    Program,
    Fragment,
    Body {
        start: usize,
        next: usize,
        exit: usize,
    },
}

impl Layout {
    pub(super) fn local(self, word: Word) -> Result<usize, Decode> {
        let absolute = usize::try_from(i32::from_le_bytes(word)).map_err(|_| Decode::Invalid)?;
        match self {
            Self::Body { start, .. } => {
                // Word zero in the synthetic fragment holds the version.
                Ok(absolute.checked_sub(start).ok_or(Decode::Invalid)? + 1)
            }
            Self::Fragment => Err(Decode::Unsupported),
            Self::Program => Ok(absolute),
        }
    }

    pub(super) fn jump(self, word: Word) -> Result<Step, Decode> {
        if let Self::Body { next, exit, .. } = self {
            let dest = usize::try_from(i32::from_le_bytes(word)).map_err(|_| Decode::Invalid)?;
            if dest == next {
                return Ok(Step::Next);
            }
            if dest == exit {
                return Ok(Step::Break);
            }
        }
        Ok(Step::Jump(self.local(word)?))
    }

    pub(super) fn allows_back_edges(self) -> bool {
        matches!(self, Self::Program)
    }
}
