//! GNU R v12 bytecode opcode constants and lookup tables.
use super::super::super::ids;
use super::super::Word;

pub(super) const MAX_VM_WORDS: usize = 4096;
pub(super) const MAX_FOR_DEPTH: u8 = 16;
pub(super) const MAX_CALL_DEPTH: u8 = 16;
pub(super) const MAX_LOOP_CNTXT_DEPTH: u8 = 16;

// GNU R v12 opcodes (exact indices from `compiler:::Opcodes.argc`).
pub(super) const GOTO: Word = 2_i32.to_le_bytes();
pub(super) const BRIFNOT: Word = 3_i32.to_le_bytes();
pub(super) const POP: Word = 4_i32.to_le_bytes();
pub(super) const DUP: Word = 5_i32.to_le_bytes();
pub(super) const PRINTVALUE: Word = 6_i32.to_le_bytes();
pub(super) const STARTLOOPCNTXT: Word = 7_i32.to_le_bytes();
pub(super) const ENDLOOPCNTXT: Word = 8_i32.to_le_bytes();
pub(super) const DOLOOPNEXT: Word = 9_i32.to_le_bytes();
pub(super) const DOLOOPBREAK: Word = 10_i32.to_le_bytes();
pub(super) const STARTFOR: Word = 11_i32.to_le_bytes();
pub(super) const STEPFOR: Word = 12_i32.to_le_bytes();
pub(super) const ENDFOR: Word = 13_i32.to_le_bytes();
pub(super) const SETLOOPVAL: Word = 14_i32.to_le_bytes();
pub(super) const INVISIBLE: Word = 15_i32.to_le_bytes();
pub(super) const LDNULL: Word = 17_i32.to_le_bytes();
pub(super) const LDTRUE: Word = 18_i32.to_le_bytes();
pub(super) const LDFALSE: Word = 19_i32.to_le_bytes();
pub(super) const DDVAL: Word = 21_i32.to_le_bytes();
pub(super) const SETVAR: Word = 22_i32.to_le_bytes();
pub(super) const GETGLOBFUN: Word = 24_i32.to_le_bytes();
pub(super) const GETSYMFUN: Word = 25_i32.to_le_bytes();
pub(super) const GETBUILTIN: Word = 26_i32.to_le_bytes();
pub(super) const GETINTLBUILTIN: Word = 27_i32.to_le_bytes();
pub(super) const CHECKFUN: Word = 28_i32.to_le_bytes();
pub(super) const MAKEPROM: Word = 29_i32.to_le_bytes();
pub(super) const DOMISSING: Word = 30_i32.to_le_bytes();
pub(super) const SETTAG: Word = 31_i32.to_le_bytes();
pub(super) const DODOTS: Word = 32_i32.to_le_bytes();
pub(super) const PUSHARG: Word = 33_i32.to_le_bytes();
pub(super) const PUSHCONSTARG: Word = 34_i32.to_le_bytes();
pub(super) const PUSHNULLARG: Word = 35_i32.to_le_bytes();
pub(super) const PUSHTRUEARG: Word = 36_i32.to_le_bytes();
pub(super) const PUSHFALSEARG: Word = 37_i32.to_le_bytes();
pub(super) const CALL: Word = 38_i32.to_le_bytes();
pub(super) const CALLBUILTIN: Word = 39_i32.to_le_bytes();
pub(super) const CALLSPECIAL: Word = 40_i32.to_le_bytes();
pub(super) const MAKECLOSURE: Word = 41_i32.to_le_bytes();
pub(super) const DOTSERR: Word = 60_i32.to_le_bytes();
pub(super) const STARTASSIGN: Word = 61_i32.to_le_bytes();
pub(super) const ENDASSIGN: Word = 62_i32.to_le_bytes();
pub(super) const STARTSUBSET: Word = 63_i32.to_le_bytes();
pub(super) const DFLTSUBSET: Word = 64_i32.to_le_bytes();
pub(super) const STARTSUBASSIGN: Word = 65_i32.to_le_bytes();
pub(super) const DFLTSUBASSIGN: Word = 66_i32.to_le_bytes();
pub(super) const STARTC: Word = 67_i32.to_le_bytes();
pub(super) const DFLTC: Word = 68_i32.to_le_bytes();
pub(super) const STARTSUBSET2: Word = 69_i32.to_le_bytes();
pub(super) const DFLTSUBSET2: Word = 70_i32.to_le_bytes();
pub(super) const STARTSUBASSIGN2: Word = 71_i32.to_le_bytes();
pub(super) const DFLTSUBASSIGN2: Word = 72_i32.to_le_bytes();
pub(super) const DOLLAR: Word = 73_i32.to_le_bytes();
pub(super) const DOLLARGETS: Word = 74_i32.to_le_bytes();
pub(super) const VECSUBSET: Word = 84_i32.to_le_bytes();
pub(super) const MATSUBSET: Word = 85_i32.to_le_bytes();
pub(super) const VECSUBASSIGN: Word = 86_i32.to_le_bytes();
pub(super) const MATSUBASSIGN: Word = 87_i32.to_le_bytes();
pub(super) const AND1ST: Word = 88_i32.to_le_bytes();
pub(super) const AND2ND: Word = 89_i32.to_le_bytes();
pub(super) const OR1ST: Word = 90_i32.to_le_bytes();
pub(super) const OR2ND: Word = 91_i32.to_le_bytes();
pub(super) const GETVAR_MISSOK: Word = 92_i32.to_le_bytes();
pub(super) const DDVAL_MISSOK: Word = 93_i32.to_le_bytes();
pub(super) const VISIBLE: Word = 94_i32.to_le_bytes();
pub(super) const SETVAR2: Word = 95_i32.to_le_bytes();
pub(super) const STARTASSIGN2: Word = 96_i32.to_le_bytes();
pub(super) const ENDASSIGN2: Word = 97_i32.to_le_bytes();
pub(super) const SETTER_CALL: Word = 98_i32.to_le_bytes();
pub(super) const GETTER_CALL: Word = 99_i32.to_le_bytes();
pub(super) const SWAP: Word = 100_i32.to_le_bytes();
pub(super) const DUP2ND: Word = 101_i32.to_le_bytes();
pub(super) const SWITCH: Word = 102_i32.to_le_bytes();
pub(super) const RETURNJMP: Word = 103_i32.to_le_bytes();
pub(super) const STARTSUBSET_N: Word = 104_i32.to_le_bytes();
pub(super) const STARTSUBASSIGN_N: Word = 105_i32.to_le_bytes();
pub(super) const VECSUBSET2: Word = 106_i32.to_le_bytes();
pub(super) const MATSUBSET2: Word = 107_i32.to_le_bytes();
pub(super) const VECSUBASSIGN2: Word = 108_i32.to_le_bytes();
pub(super) const MATSUBASSIGN2: Word = 109_i32.to_le_bytes();
pub(super) const STARTSUBSET2_N: Word = 110_i32.to_le_bytes();
pub(super) const STARTSUBASSIGN2_N: Word = 111_i32.to_le_bytes();
pub(super) const SUBSET_N: Word = 112_i32.to_le_bytes();
pub(super) const SUBSET2_N: Word = 113_i32.to_le_bytes();
pub(super) const SUBASSIGN_N: Word = 114_i32.to_le_bytes();
pub(super) const SUBASSIGN2_N: Word = 115_i32.to_le_bytes();
pub(super) const MATH1: Word = 118_i32.to_le_bytes();
pub(super) const DOTCALL: Word = 119_i32.to_le_bytes();
pub(super) const BASEGUARD: Word = 123_i32.to_le_bytes();
pub(super) const INCLNK: Word = 124_i32.to_le_bytes();
pub(super) const DECLNK: Word = 125_i32.to_le_bytes();
pub(super) const DECLNK_N: Word = 126_i32.to_le_bytes();
pub(super) const INCLNKSTK: Word = 127_i32.to_le_bytes();
pub(super) const DECLNKSTK: Word = 128_i32.to_le_bytes();

/// GNU R v12 `math1funs` table (`src/main/eval.c` `MATH1_OP`, indices `0..=23`).
pub(super) const MATH1_TABLE: [ids::PrimitiveId; 24] = [
    ids::FLOOR,    // 0
    ids::CEILING,  // 1
    ids::SIGN,     // 2
    ids::EXPM1,    // 3
    ids::LOG1P,    // 4
    ids::COS,      // 5
    ids::SIN,      // 6
    ids::TAN,      // 7
    ids::ACOS,     // 8
    ids::ASIN,     // 9
    ids::ATAN,     // 10
    ids::COSH,     // 11
    ids::SINH,     // 12
    ids::TANH_F,   // 13
    ids::ACOSH,    // 14
    ids::ASINH,    // 15
    ids::ATANH,    // 16
    ids::LGAMMAFN, // 17
    ids::GAMMAFN,  // 18
    ids::DIGAMMA,  // 19
    ids::TRIGAMMA, // 20
    ids::COSPI,    // 21
    ids::SINPI,    // 22
    ids::TANPI,    // 23
];

pub(in crate::eval::jit::imported) fn binary(word: Word) -> Option<ids::PrimitiveId> {
    Some(match i32::from_le_bytes(word) {
        44 => ids::ADD,
        45 => ids::SUB,
        46 => ids::MUL,
        47 => ids::DIV,
        48 => ids::POW,
        51 => ids::EQ,
        52 => ids::NE,
        53 => ids::LT,
        54 => ids::LE,
        55 => ids::GE,
        56 => ids::GT,
        57 => ids::AND,
        58 => ids::OR,
        117 => ids::LOG,
        120 => ids::COLON,
        _ => return None,
    })
}

pub(super) fn unary(word: Word) -> Option<ids::PrimitiveId> {
    Some(match i32::from_le_bytes(word) {
        42 => ids::SUB,
        43 => ids::ADD,
        49 => ids::SQRT,
        50 => ids::EXP,
        59 => ids::NOT,
        116 => ids::LOG,
        121 => ids::SEQ_ALONG,
        122 => ids::SEQ_LEN,
        _ => return None,
    })
}

pub(super) fn predicate(word: Word) -> Option<ids::PrimitiveId> {
    Some(match i32::from_le_bytes(word) {
        75 => ids::IS_NULL,
        76 => ids::IS_LOGICAL_FN,
        77 => ids::IS_INTEGER_FN,
        78 => ids::IS_DOUBLE_FN,
        79 => ids::IS_COMPLEX,
        80 => ids::IS_CHARACTER_FN,
        81 => ids::IS_SYMBOL,
        82 => ids::IS_OBJECT,
        83 => ids::IS_NUMERIC_FN,
        _ => return None,
    })
}
