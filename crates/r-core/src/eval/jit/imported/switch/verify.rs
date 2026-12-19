//! Control-flow boundary checks and fixed-point stack/frame verification.
use super::super::Decode;
use super::ir::{Block, ClosureSpec, Layout, Step, SwitchSpec};
use super::opcodes::{MAX_CALL_DEPTH, MAX_FOR_DEPTH, MAX_LOOP_CNTXT_DEPTH};

#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameDepths {
    for_depth: u8,
    call_depth: u8,
    cntxt_depth: u8,
    /// Bit `k` (`0..MAX_CALL_DEPTH`) is set when call frame `k` has an untagged
    /// argument on top that `SETTAG` may legally label.
    taggable_mask: u16,
}

impl FrameDepths {
    fn push_call(self) -> Self {
        Self {
            call_depth: self.call_depth + 1,
            taggable_mask: self.taggable_mask & !(1u16 << self.call_depth),
            ..self
        }
    }

    fn pop_call(self) -> Self {
        let new_depth = self.call_depth - 1;
        Self {
            call_depth: new_depth,
            taggable_mask: self.taggable_mask & !(1u16 << new_depth),
            ..self
        }
    }

    fn top_taggable(self) -> bool {
        self.call_depth > 0 && (self.taggable_mask & (1u16 << (self.call_depth - 1))) != 0
    }

    fn set_top_taggable(self, value: bool) -> Self {
        let bit = 1u16 << (self.call_depth - 1);
        let mask = if value {
            self.taggable_mask | bit
        } else {
            self.taggable_mask & !bit
        };
        Self {
            taggable_mask: mask,
            ..self
        }
    }
}

fn push_bits(depths: u64, n: u32) -> Result<u64, Decode> {
    if n == 0 {
        return Ok(depths);
    }
    if n >= 64 || (depths >> (64 - n)) != 0 {
        return Err(Decode::Unsupported);
    }
    Ok(depths << n)
}

fn require_min(depths: u64, min: u32) -> Result<(), Decode> {
    if min == 0 {
        return Ok(());
    }
    let mask = if min >= 64 {
        u64::MAX
    } else {
        (1u64 << min) - 1
    };
    if depths & mask != 0 {
        return Err(Decode::Invalid);
    }
    Ok(())
}

struct Verifier<'a> {
    steps: &'a [Option<(Step, usize)>],
    incoming: &'a mut [u64],
    frame_depths: Vec<Option<FrameDepths>>,
    worklist: Vec<usize>,
}

impl Verifier<'_> {
    fn propagate(
        &mut self,
        dest: usize,
        new_depths: u64,
        new_frames: FrameDepths,
    ) -> Result<(), Decode> {
        if dest >= self.steps.len() || self.steps[dest].is_none() {
            return Err(Decode::Invalid);
        }
        if let Some(existing) = self.frame_depths[dest] {
            if existing != new_frames {
                return Err(Decode::Invalid);
            }
        } else {
            self.frame_depths[dest] = Some(new_frames);
        }
        let merged = self.incoming[dest] | new_depths;
        if merged != self.incoming[dest] {
            self.incoming[dest] = merged;
            self.worklist.push(dest);
        }
        Ok(())
    }
}

pub(super) fn verify(
    steps: Vec<Option<(Step, usize)>>,
    closures: Vec<ClosureSpec>,
    switches: Vec<SwitchSpec>,
    start_pc: usize,
    mut incoming: Vec<u64>,
    layout: Layout,
) -> Result<Block, Decode> {
    // Verify every jump / switch target lands on a decoded instruction boundary
    // and respect fragment/body acyclicity even for dead jumps.
    let check_target = |dest: usize, next: usize, forward_only: bool| -> Result<(), Decode> {
        if (!layout.allows_back_edges() || forward_only) && dest < next {
            return Err(if forward_only {
                Decode::Invalid
            } else {
                Decode::Unsupported
            });
        }
        if dest < start_pc || dest >= steps.len() || steps[dest].is_none() {
            return Err(Decode::Invalid);
        }
        Ok(())
    };

    for (pc, entry) in steps.iter().enumerate() {
        let Some(&(op, next)) = entry.as_ref() else {
            continue;
        };
        match op {
            Step::Jump(dest)
            | Step::Branch(_, dest)
            | Step::StartFor(_, _, dest)
            | Step::AdvanceFor(dest)
            | Step::StartLoopCntxt(_, dest) => check_target(dest, next, false)?,
            Step::And1st(_, dest)
            | Step::Or1st(_, dest)
            | Step::BaseGuard(_, _, dest)
            | Step::StartSubset(_, _, dest)
            | Step::StartSubassign(_, _, dest)
            | Step::StartSubsetN(_, _, dest)
            | Step::StartSubassignN(_, _, dest) => check_target(dest, next, true)?,
            Step::Switch(idx) => {
                let spec = &switches[idx];
                if let Some(chars) = &spec.char_offsets {
                    for &dest in chars {
                        check_target(dest, next, false)?;
                    }
                }
                for &dest in &spec.num_offsets {
                    check_target(dest, next, false)?;
                }
            }
            _ => {}
        }
        if incoming[pc] != 0 && steps[pc].is_none() {
            return Err(Decode::Invalid);
        }
    }
    for (pc, &mask) in incoming.iter().enumerate() {
        if mask != 0 && steps[pc].is_none() {
            return Err(Decode::Invalid);
        }
    }

    // Phase 2: Fixed-point stack-depth, for-depth, call-depth, and loop-context verification.
    let mut frame_depths: Vec<Option<FrameDepths>> = vec![None; steps.len()];
    let mut worklist = Vec::new();
    for (pc, &mask) in incoming.iter().enumerate() {
        if mask != 0 {
            frame_depths[pc] = Some(FrameDepths {
                for_depth: 0,
                call_depth: 0,
                cntxt_depth: 0,
                taggable_mask: 0,
            });
            worklist.push(pc);
        }
    }

    let mut verifier = Verifier {
        steps: &steps,
        incoming: &mut incoming,
        frame_depths,
        worklist,
    };

    while let Some(pc) = verifier.worklist.pop() {
        let Some((op, next)) = verifier.steps[pc] else {
            return Err(Decode::Invalid);
        };
        let depths = verifier.incoming[pc];
        let fd = verifier.frame_depths[pc].ok_or(Decode::Invalid)?;

        match op {
            Step::Nop | Step::Invisible | Step::Visible => {
                verifier.propagate(next, depths, fd)?;
            }
            Step::Get(_)
            | Step::GetMissOk(_)
            | Step::Load(_)
            | Step::Logical(_)
            | Step::MakeClosure(_)
            | Step::CallSpecial(_) => {
                let after = push_bits(depths, 1)?;
                verifier.propagate(next, after, fd)?;
            }
            Step::DotsErr | Step::DoLoopNext | Step::DoLoopBreak => {}
            Step::PrintValue => {
                require_min(depths, 1)?;
                verifier.propagate(next, depths >> 1, fd)?;
            }
            Step::Dup => {
                require_min(depths, 1)?;
                let after = push_bits(depths, 1)?;
                verifier.propagate(next, after, fd)?;
            }
            Step::Dup2nd => {
                require_min(depths, 2)?;
                let after = push_bits(depths, 1)?;
                verifier.propagate(next, after, fd)?;
            }
            Step::Swap => {
                require_min(depths, 2)?;
                verifier.propagate(next, depths, fd)?;
            }
            Step::Set(_)
            | Step::SetSuper(_)
            | Step::Unary(..)
            | Step::Predicate(_)
            | Step::Dollar(..) => {
                require_min(depths, 1)?;
                verifier.propagate(next, depths, fd)?;
            }
            Step::DollarGets(..) => {
                require_min(depths, 2)?;
                verifier.propagate(next, depths >> 1, fd)?;
            }
            Step::Pop | Step::SetLoopVal => {
                require_min(depths, 1)?;
                verifier.propagate(next, depths >> 1, fd)?;
            }
            Step::Binary(..) | Step::And2nd(_) | Step::Or2nd(_) => {
                require_min(depths, 2)?;
                verifier.propagate(next, depths >> 1, fd)?;
            }
            Step::PushFun(_) => {
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                verifier.propagate(next, depths, fd.push_call())?;
            }
            Step::CheckFun => {
                require_min(depths, 1)?;
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                verifier.propagate(next, depths >> 1, fd.push_call())?;
            }
            Step::MakeProm(_)
            | Step::DoMissing
            | Step::PushConstArg(_)
            | Step::PushNullArg
            | Step::PushBoolArg(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                verifier.propagate(next, depths, fd.set_top_taggable(true))?;
            }
            Step::DoDots => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                verifier.propagate(next, depths, fd.set_top_taggable(false))?;
            }
            Step::SetTag(_) => {
                if !fd.top_taggable() {
                    return Err(Decode::Invalid);
                }
                verifier.propagate(next, depths, fd.set_top_taggable(false))?;
            }
            Step::PushArg => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 1)?;
                verifier.propagate(next, depths >> 1, fd.set_top_taggable(true))?;
            }
            Step::Call(..) | Step::CallBuiltin(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                let after = push_bits(depths, 1)?;
                verifier.propagate(next, after, fd.pop_call())?;
            }
            Step::SetterCall(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 2)?;
                verifier.propagate(next, depths >> 1, fd.pop_call())?;
            }
            Step::GetterCall(_) => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 2)?;
                let after = push_bits(depths, 1)?;
                verifier.propagate(next, after, fd.pop_call())?;
            }
            Step::DotCall(_, nargs) => {
                // GNU R's DOTCALL operand counts arguments *after* `.NAME`, so
                // it consumes `nargs + 1` stack slots and pushes 1 result.
                let n = u32::try_from(nargs).map_err(|_| Decode::Invalid)?;
                require_min(depths, n + 1)?;
                let after = depths >> n;
                verifier.propagate(next, after, fd)?;
            }
            Step::StartAssign(..) => {
                require_min(depths, 1)?;
                let after = push_bits(depths, 2)?;
                verifier.propagate(next, after, fd)?;
            }
            Step::EndAssign(..) => {
                require_min(depths, 2)?;
                verifier.propagate(next, depths >> 1, fd)?;
            }
            Step::StartSubset(_, _, end_pc) => {
                require_min(depths, 1)?;
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                verifier.propagate(end_pc, depths, fd)?;
                verifier.propagate(next, depths, fd.push_call())?;
            }
            Step::DfltSubset => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 1)?;
                verifier.propagate(next, depths, fd.pop_call())?;
            }
            Step::StartSubassign(_, _, end_pc) => {
                require_min(depths, 2)?;
                if fd.call_depth >= MAX_CALL_DEPTH {
                    return Err(Decode::Unsupported);
                }
                verifier.propagate(end_pc, depths >> 1, fd)?;
                verifier.propagate(next, depths, fd.push_call())?;
            }
            Step::DfltSubassign => {
                if fd.call_depth == 0 {
                    return Err(Decode::Invalid);
                }
                require_min(depths, 2)?;
                verifier.propagate(next, depths >> 1, fd.pop_call())?;
            }
            Step::StartSubsetN(_, _, end_pc) => {
                require_min(depths, 1)?;
                verifier.propagate(end_pc, depths, fd)?;
                verifier.propagate(next, depths, fd)?;
            }
            Step::SubsetN(_, _, nargs) => {
                let n = u32::try_from(nargs).map_err(|_| Decode::Invalid)?;
                require_min(depths, n + 1)?;
                verifier.propagate(next, depths >> n, fd)?;
            }
            Step::StartSubassignN(_, _, end_pc) => {
                require_min(depths, 2)?;
                verifier.propagate(end_pc, depths >> 1, fd)?;
                verifier.propagate(next, depths, fd)?;
            }
            Step::SubassignN(_, _, nargs) => {
                let n = u32::try_from(nargs).map_err(|_| Decode::Invalid)?;
                require_min(depths, n + 2)?;
                verifier.propagate(next, depths >> (n + 1), fd)?;
            }
            Step::Jump(dest) => {
                verifier.propagate(dest, depths, fd)?;
            }
            Step::Branch(_, dest) => {
                require_min(depths, 1)?;
                let after = depths >> 1;
                verifier.propagate(dest, after, fd)?;
                verifier.propagate(next, after, fd)?;
            }
            Step::Switch(idx) => {
                require_min(depths, 1)?;
                let after = depths >> 1;
                let spec = &switches[idx];
                if let Some(chars) = &spec.char_offsets {
                    for &dest in chars {
                        verifier.propagate(dest, after, fd)?;
                    }
                }
                for &dest in &spec.num_offsets {
                    verifier.propagate(dest, after, fd)?;
                }
            }
            Step::And1st(_, dest) | Step::Or1st(_, dest) => {
                require_min(depths, 1)?;
                verifier.propagate(dest, depths, fd)?;
                verifier.propagate(next, depths, fd)?;
            }
            Step::BaseGuard(_, _, dest) => {
                let skip_depths = push_bits(depths, 1)?;
                verifier.propagate(dest, skip_depths, fd)?;
                verifier.propagate(next, depths, fd)?;
            }
            Step::StartLoopCntxt(_, end_pc) => {
                if fd.cntxt_depth >= MAX_LOOP_CNTXT_DEPTH {
                    return Err(Decode::Unsupported);
                }
                let next_fd = FrameDepths {
                    cntxt_depth: fd.cntxt_depth + 1,
                    ..fd
                };
                verifier.propagate(end_pc, depths, next_fd)?;
                verifier.propagate(next, depths, next_fd)?;
            }
            Step::EndLoopCntxt(_) => {
                if fd.cntxt_depth == 0 {
                    return Err(Decode::Invalid);
                }
                let next_fd = FrameDepths {
                    cntxt_depth: fd.cntxt_depth - 1,
                    ..fd
                };
                verifier.propagate(next, depths, next_fd)?;
            }
            Step::StartFor(_, _, step_pc) => {
                require_min(depths, 1)?;
                if fd.for_depth >= MAX_FOR_DEPTH {
                    return Err(Decode::Unsupported);
                }
                let next_fd = FrameDepths {
                    for_depth: fd.for_depth + 1,
                    ..fd
                };
                verifier.propagate(step_pc, depths >> 1, next_fd)?;
            }
            Step::AdvanceFor(body_pc) => {
                if fd.for_depth == 0 {
                    return Err(Decode::Invalid);
                }
                verifier.propagate(body_pc, depths, fd)?;
                verifier.propagate(next, depths, fd)?;
            }
            Step::EndFor => {
                if fd.for_depth == 0 {
                    return Err(Decode::Invalid);
                }
                let after = push_bits(depths, 1)?;
                let next_fd = FrameDepths {
                    for_depth: fd.for_depth - 1,
                    ..fd
                };
                verifier.propagate(next, after, next_fd)?;
            }
            Step::Next | Step::Break => {}
            Step::Return | Step::ReturnJmp | Step::LoopReturn => {
                require_min(depths, 1)?;
            }
        }
    }

    Ok(Block {
        steps: steps.into_boxed_slice(),
        closures: closures.into_boxed_slice(),
        switches: switches.into_boxed_slice(),
    })
}
