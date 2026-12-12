//! GNU lazy-load admission. A public unserialize may retain the source
//! of an obsolete closure, but a package record must identify bad code.
use super::{GNU_BC_MIN_VERSION, GNU_BC_VERSION};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BytecodeIssue {
    MissingVersion,
    Unsupported(i32),
    MissingSource,
    EmptyCode,
    Unknown { pc: usize, op: i32 },
    Truncated { pc: usize, op: i32 },
    Constant { pc: usize, index: i32 },
    Branch { pc: usize, target: i32 },
}

impl std::fmt::Display for BytecodeIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown { pc, op } => write!(f, "unknown bytecode opcode {op} at word {pc}"),
            Self::Truncated { pc, op } => write!(f, "truncated bytecode opcode {op} at word {pc}"),
            Self::Constant { pc, index } => {
                write!(f, "invalid bytecode constant {index} at word {pc}")
            }
            Self::Branch { pc, target } => {
                write!(f, "invalid bytecode target {target} at word {pc}")
            }
            Self::MissingVersion => write!(f, "malformed bytecode without a version word"),
            Self::Unsupported(version) => write!(
                f,
                "bytecode version {version}, outside the pinned GNU range {GNU_BC_MIN_VERSION}..{GNU_BC_VERSION}"
            ),
            Self::MissingSource => write!(f, "malformed bytecode without a source constant"),
            Self::EmptyCode => write!(f, "malformed bytecode without an instruction"),
        }
    }
}

// GNU R r90451, src/main/eval.c OP(name, argc), also
// src/library/compiler/R/cmp.R Opcodes.argc and *.OP number assignments.
// Each index is an opcode. Width excludes the initial opcode word.
pub(crate) const WIDTHS: [u8; 129] = [
    0, // 0 BCMISMATCH
    0, // 1 RETURN
    1, // 2 GOTO
    2, // 3 BRIFNOT
    0, // 4 POP
    0, // 5 DUP
    0, // 6 PRINTVALUE
    2, // 7 STARTLOOPCNTXT
    1, // 8 ENDLOOPCNTXT
    0, // 9 DOLOOPNEXT
    0, // 10 DOLOOPBREAK
    3, // 11 STARTFOR
    1, // 12 STEPFOR
    0, // 13 ENDFOR
    0, // 14 SETLOOPVAL
    0, // 15 INVISIBLE
    1, // 16 LDCONST
    0, // 17 LDNULL
    0, // 18 LDTRUE
    0, // 19 LDFALSE
    1, // 20 GETVAR
    1, // 21 DDVAL
    1, // 22 SETVAR
    1, // 23 GETFUN
    1, // 24 GETGLOBFUN
    1, // 25 GETSYMFUN
    1, // 26 GETBUILTIN
    1, // 27 GETINTLBUILTIN
    0, // 28 CHECKFUN
    1, // 29 MAKEPROM
    0, // 30 DOMISSING
    1, // 31 SETTAG
    0, // 32 DODOTS
    0, // 33 PUSHARG
    1, // 34 PUSHCONSTARG
    0, // 35 PUSHNULLARG
    0, // 36 PUSHTRUEARG
    0, // 37 PUSHFALSEARG
    1, // 38 CALL
    1, // 39 CALLBUILTIN
    1, // 40 CALLSPECIAL
    1, // 41 MAKECLOSURE
    1, // 42 UMINUS
    1, // 43 UPLUS
    1, // 44 ADD
    1, // 45 SUB
    1, // 46 MUL
    1, // 47 DIV
    1, // 48 EXPT
    1, // 49 SQRT
    1, // 50 EXP
    1, // 51 EQ
    1, // 52 NE
    1, // 53 LT
    1, // 54 LE
    1, // 55 GE
    1, // 56 GT
    1, // 57 AND
    1, // 58 OR
    1, // 59 NOT
    0, // 60 DOTSERR
    1, // 61 STARTASSIGN
    1, // 62 ENDASSIGN
    2, // 63 STARTSUBSET
    0, // 64 DFLTSUBSET
    2, // 65 STARTSUBASSIGN
    0, // 66 DFLTSUBASSIGN
    2, // 67 STARTC
    0, // 68 DFLTC
    2, // 69 STARTSUBSET2
    0, // 70 DFLTSUBSET2
    2, // 71 STARTSUBASSIGN2
    0, // 72 DFLTSUBASSIGN2
    2, // 73 DOLLAR
    2, // 74 DOLLARGETS
    0, // 75 ISNULL
    0, // 76 ISLOGICAL
    0, // 77 ISINTEGER
    0, // 78 ISDOUBLE
    0, // 79 ISCOMPLEX
    0, // 80 ISCHARACTER
    0, // 81 ISSYMBOL
    0, // 82 ISOBJECT
    0, // 83 ISNUMERIC
    1, // 84 VECSUBSET
    1, // 85 MATSUBSET
    1, // 86 VECSUBASSIGN
    1, // 87 MATSUBASSIGN
    2, // 88 AND1ST
    1, // 89 AND2ND
    2, // 90 OR1ST
    1, // 91 OR2ND
    1, // 92 GETVAR_MISSOK
    1, // 93 DDVAL_MISSOK
    0, // 94 VISIBLE
    1, // 95 SETVAR2
    1, // 96 STARTASSIGN2
    1, // 97 ENDASSIGN2
    2, // 98 SETTER_CALL
    1, // 99 GETTER_CALL
    0, // 100 SWAP
    0, // 101 DUP2ND
    4, // 102 SWITCH
    0, // 103 RETURNJMP
    2, // 104 STARTSUBSET_N
    2, // 105 STARTSUBASSIGN_N
    1, // 106 VECSUBSET2
    1, // 107 MATSUBSET2
    1, // 108 VECSUBASSIGN2
    1, // 109 MATSUBASSIGN2
    2, // 110 STARTSUBSET2_N
    2, // 111 STARTSUBASSIGN2_N
    2, // 112 SUBSET_N
    2, // 113 SUBSET2_N
    2, // 114 SUBASSIGN_N
    2, // 115 SUBASSIGN2_N
    1, // 116 LOG
    1, // 117 LOGBASE
    2, // 118 MATH1
    2, // 119 DOTCALL
    1, // 120 COLON
    1, // 121 SEQALONG
    1, // 122 SEQLEN
    2, // 123 BASEGUARD
    0, // 124 INCLNK
    0, // 125 DECLNK
    1, // 126 DECLNK_N
    0, // 127 INCLNKSTK
    0, // 128 DECLNKSTK
];

/// Public unserialize retains the source of obsolete code and reports
/// unknown instructions. Lazy loads also validate pool operands and branch
/// boundaries before a promise can run. This does not grant execution
/// permission: imported::lower still proves the applicable instruction plan.
pub(super) fn validate(
    words: &[i32],
    constants: usize,
    mut boundaries: Option<&mut [u8]>,
) -> Result<i32, BytecodeIssue> {
    use BytecodeIssue::*;
    let Some((&version, code)) = words.split_first() else {
        return Err(MissingVersion);
    };
    if !(GNU_BC_MIN_VERSION..=GNU_BC_VERSION).contains(&version) {
        return if boundaries.is_some() {
            Err(Unsupported(version))
        } else {
            Ok(version)
        };
    }
    if code.is_empty() {
        return Err(EmptyCode);
    }
    if constants == 0 {
        return Err(MissingSource);
    }
    // GNU R_bcEncode recognizes the historical two-word mismatch marker.
    if code == [0] && boundaries.is_none() {
        return Ok(2);
    }
    let mut pc = 1;
    while pc < words.len() {
        let op = words[pc];
        let Some(&width) = WIDTHS.get(op as usize) else {
            return Err(Unknown { pc, op });
        };
        if op == 0 {
            return Err(Unknown { pc, op });
        }
        let end = pc + 1 + usize::from(width);
        let args = words.get(pc + 1..end).ok_or(Truncated { pc, op })?;
        if let Some(map) = boundaries.as_deref_mut() {
            map[pc] = 1;
            // Immediates and jump offsets are never pool indices. All
            // other instructions with operands start with a constant.
            let n = match op {
                2 | 7 | 8 | 12 | 126 => 0,
                11 | 73 | 74 | 98 => 2,
                102 => 4,
                _ => args.len().min(1),
            };
            for &index in &args[..n] {
                if index as usize >= constants {
                    return Err(Constant { pc, index });
                }
            }
        }
        pc = end;
    }
    if let Some(map) = boundaries {
        let mut pc = 1;
        while pc < words.len() {
            let op = words[pc];
            let next = pc + 1 + usize::from(WIDTHS[op as usize]);
            if matches!(
                op,
                2 | 3
                    | 7
                    | 11
                    | 12
                    | 63
                    | 65
                    | 67
                    | 69
                    | 71
                    | 88
                    | 90
                    | 104
                    | 105
                    | 110
                    | 111
                    | 123
            ) {
                let target = words[next - 1];
                if map.get(target as usize) != Some(&1) {
                    return Err(Branch { pc, target });
                }
            }
            pc = next;
        }
    }
    Ok(GNU_BC_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(words: &[i32], count: usize) -> Result<i32, BytecodeIssue> {
        validate(words, count, Some(&mut vec![0; words.len()]))
    }

    #[test]
    fn opcode_widths_reject_every_truncated_operand_sequence() {
        for (op, &width) in WIDTHS.iter().enumerate().skip(1) {
            let mut words = vec![GNU_BC_VERSION, op as i32];
            for _ in 0..width {
                assert!(matches!(
                    check(&words, 2),
                    Err(BytecodeIssue::Truncated { .. })
                ));
                words.push(1);
            }
            assert_eq!(check(&words, 2), Ok(GNU_BC_VERSION));
        }
    }

    #[test]
    fn code_addresses_and_constant_indices_use_different_domains() {
        let mut words = [12, 20, 1, 3, 0, 7, 17, 1];
        assert_eq!(check(&words, 2), Ok(12));
        for index in [-1, 2, i32::MAX] {
            words[4] = index;
            assert_eq!(
                check(&words, 2),
                Err(BytecodeIssue::Constant { pc: 3, index })
            );
        }
        words[4] = 0;
        for target in [-1, 0, 2, 4, 5, 8, i32::MAX] {
            words[5] = target;
            assert_eq!(
                check(&words, 2),
                Err(BytecodeIssue::Branch { pc: 3, target })
            );
        }
        assert_eq!(
            check(&[12, 102, 0, 1, 2, 3], 3),
            Err(BytecodeIssue::Constant { pc: 1, index: 3 })
        );
    }
}
