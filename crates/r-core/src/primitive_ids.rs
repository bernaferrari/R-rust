//! Primitive identities shared by the evaluator, registry, and domain crates.

pub use PrimitiveId::*;

/// The discriminants preserve the registry's historical numbering.
/// GNU serialization identifies a primitive by its R name.
#[repr(u32)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrimitiveId {
    ADD = 1,
    SUB = 2,
    MUL = 3,
    DIV = 4,
    /// Special forms — unevaluated operands, exactly as GNU treats them.
    IF = 10,
    BRACE = 11,
    ASSIGN = 12,
    SUPERASSIGN = 13,
    RETURN = 14,
    WHILE = 15,
    REPEAT = 16,
    FOR = 17,
    BREAK = 18,
    NEXT = 19,
    /// Comparisons — eager operands, logical results.
    LT = 20,
    GT = 21,
    LE = 22,
    GE = 23,
    EQ = 24,
    NE = 25,
    /// Closure construction — captures formals, body, and defining env.
    FUNCTION = 26,
    /// Data construction and access.
    CONCAT = 30,
    SUBSET = 31,
    LENGTH = 32,
    COLON = 33,
    /// Grouping — `(x)` parses as a call to the parenthesis primitive.
    PAREN = 34,
    /// Logic operators — elementwise (&, |, !) and short-circuit (&&, ||).
    AND = 40,
    OR = 41,
    NOT = 42,
    SHORT_AND = 43,
    SHORT_OR = 44,
    /// Reductions — fold a vector to a scalar with NA propagation.
    SUM = 50,
    PROD = 51,
    MIN = 52,
    MAX = 53,
    /// Power — always real-valued in GNU, even for integer operands.
    POW = 58,
    /// Modulo — integer-preserving like the other arithmetic operators.
    MOD = 90,
    /// Elementwise math — real-valued unary functions.
    SQRT = 54,
    /// Exact extraction — `x[[i]]` unboxes a single element.
    EXTRACT = 59,
    /// List construction — variadic heterogeneous collection.
    LIST = 60,
    /// String operations.
    PASTE = 61,
    PASTE0 = 64,
    /// Subscript replacement — `[<-` returns the modified copy.
    SUBSET_ASSIGN = 65,
    /// Apply family — lapply/sapply iteration over closures.
    LAPPLY = 72,
    /// List flattening.
    UNLIST = 74,
    /// Sequence and repetition constructors.
    SEQ = 75,
    SEQ_LEN = 76,
    REP = 77,
    /// Statistical reductions and NA predicates.
    MEAN = 78,
    VAR = 79,
    SD = 80,
    MEDIAN = 81,
    IS_NA = 82,
    /// Vector utilities — ordering, selection, vectorized conditional.
    SORT = 83,
    REV = 84,
    UNIQUE = 85,
    WHICH = 86,
    ANY = 87,
    ALL = 88,
    IFELSE = 89,
    /// Error control and membership.
    STOP = 91,
    IN = 92,
    MATCH = 93,
    /// Environment primitives — user-level creation and introspection.
    NEW_ENV = 94,
    EXISTS = 95,
    LS = 96,
    /// Dollar replacement — `$<-` assigns by name.
    DOLLAR_ASSIGN = 97,
    /// Output and visibility.
    CAT = 98,
    INVISIBLE = 99,
    /// Condition handling — tryCatch and condition introspection.
    TRYCATCH = 104,
    CONDITION_MESSAGE = 105,
    /// Type introspection, structure manipulation, environment access.
    TYPEOF = 106,
    // Former structure slot 107 is reserved. GNU defines it in base R.
    ASSIGN_FN = 108,
    GET = 109,
    CHARACTER_CTOR = 110,
    /// Attribute accessors and their replacement forms.
    DIMNAMES = 111,
    DIMNAMES_ASSIGN = 112,
    CLASS = 113,
    CLASS_ASSIGN = 114,
    ROWNAMES = 115,
    ROWNAMES_ASSIGN = 116,
    COLNAMES = 117,
    COLNAMES_ASSIGN = 118,
    /// Text file I/O — the architecturally permanent slice of the tempfile
    /// cluster (save/load/RDS wire formats are dropped by design).
    TEMPFILE = 119,
    WRITELINES = 120,
    READLINES = 121,
    FILE_EXISTS = 122,
    FILE_REMOVE = 123,
    FILE_COPY = 124,
    FILE_RENAME = 125,
    SUPPRESS_WARNINGS = 126,
    AS_LOGICAL = 127,
    /// Attribute reflection and vector resizing.
    ATTR = 128,
    ATTR_ASSIGN = 129,
    ATTRIBUTES = 130,
    ATTRIBUTES_ASSIGN = 131,
    IS_NULL = 132,
    LENGTH_ASSIGN = 133,
    FILE_PATH = 134,
    /// Data frame construction — the list-of-columns object shape GNU's
    /// statistical surface is built on.
    DATA_FRAME = 135,
    /// Split-apply-combine over grouped vectors.
    AGGREGATE = 136,
    /// Factor construction and introspection — classed integer codes with
    /// level labels.
    FACTOR = 137,
    LEVELS = 138,
    LEVELS_ASSIGN = 139,
    UNCLASS = 140,
    TEMPDIR = 141,
    /// C-style string formatting.
    SPRINTF = 142,
    /// System environment and file removal.
    SYS_SETENV = 143,
    SYS_GETENV = 144,
    SYS_UNSETENV = 145,
    UNLINK = 146,
    /// The .Internal support surface — translation, condition, and state
    /// pieces GNU routes through the internal table.
    INTERNAL = 156,
    PRIMITIVE_FN = 157,
    WARNING = 158,
    GETTEXT = 159,
    NGETTEXT = 160,
    BINDTEXTDOMAIN = 161,
    GETERRMESSAGE = 162,
    SETERRMESSAGE = 163,
    INTERRUPTS_SUSPENDED = 164,
    IS_PRIMITIVE = 165,
    IS_TRUE = 166,
    /// Object persistence — RBG1 roundtrips replacing the dropped GNU
    /// wire formats.
    SAVE = 168,
    LOAD = 169,
    RM = 170,
    AS_VECTOR = 171,
    AS_CHARACTER = 172,
    TSP = 173,
    TSP_ASSIGN = 174,
    /// Environment references and structural comparison.
    SETNAMES = 175,
    IDENTICAL = 176,
    GLOBALENV = 177,
    BASEENV = 178,
    ENVIRONMENT_NAME = 179,
    ENVIRONMENT = 180,
    R_VERSION_FN = 181,
    GET_RVERSION = 182,
    IS_LIST = 183,
    /// N-dimensional array construction.
    ARRAY = 184,
    IS_ARRAY = 185,
    /// The Date surface — ISO parsing, calendar labels, difftime.
    AS_DATE = 186,
    FORMAT = 190,
    IS_UNSORTED = 191,
    TOSTRING = 192,
    CAPTURE_OUTPUT = 193,
    ROW_NAMES = 194,
    ROW_NAMES_SET = 195,
    VAPPLY = 197,
    AS_POSIXCT = 198,
    PROC_TIME = 199,
    QUOTE = 200,
    TILDE = 201,
    IS_CALL = 202,
    IS_ENVIRONMENT = 203,
    XTABS = 204,
    SIN = 205,
    COS = 206,
    SINH = 207,
    COSH = 208,
    TANH_F = 209,
    COMPLEX_CTOR = 210,
    AS_COMPLEX = 211,
    RE_C = 212,
    IM_C = 213,
    MOD_C = 214,
    ARG_C = 215,
    CONJ_C = 216,
    IS_COMPLEX = 217,
    AS_RAW = 218,
    IS_RAW = 219,
    MODE_FN = 220,
    STORAGE_MODE = 221,
    EXPRESSION_FN = 222,
    RAW_CTOR = 223,
    VECTOR_FN = 224,
    IDENTITY_FN = 225,
    PARSE_FN = 226,
    EVAL_FN = 227,
    DEPARSE1 = 228,
    DPUT = 229,
    DGET = 230,
    INHERITS = 231,
    DIRNAME = 232,
    GREGEXPR = 233,
    GSUB = 234,
    SUB_FN = 235,
    FORMALS = 236,
    OPTIONS_FN = 237,
    GET_OPTION = 238,
    CBIND = 239,
    RBIND = 240,
    IS_NUMERIC_FN = 241,
    IS_INTEGER_FN = 242,
    IS_DOUBLE_FN = 243,
    IS_LOGICAL_FN = 244,
    IS_CHARACTER_FN = 245,
    SUBSTITUTE_FN = 246,
    DNORM = 247,
    PNORM = 248,
    QNORM = 249,
    DPOIS = 250,
    PPOIS = 251,
    DBINOM = 252,
    PBINOM = 253,
    MESSAGE_FN = 254,
    MISSING_FN = 255,
    PARENT_ENV = 256,
    ORDER_FN = 257,
    RANK_FN = 258,
    ORDERED_FN = 259,
    IS_ORDERED = 260,
    IS_FACTOR = 261,
    NA_OMIT = 262,
    NA_EXCLUDE = 263,
    PBETA = 264,
    DBETA = 265,
    QBETA = 266,
    FIND_FN = 267,
    USEMETHOD = 268,
    NEXTMETHOD = 269,
    EMPTYENV = 271,
    AS_INTEGER = 272,
    AS_NUMERIC = 273,
    STOPIFNOT = 274,
    SEQUENCE = 275,
    REP_INT = 276,
    REP_LEN = 277,
    DT = 278,
    PT = 279,
    QT = 280,
    SAMPLE = 281,
    SAMPLE_INT = 282,
    BUILTINS = 283,
    REGEXEC = 284,
    DF = 285,
    PF = 286,
    QF = 287,
    SUBSTR = 288,
    FILE_FN = 289,
    ISOPEN = 290,
    CLOSE_FN = 291,
    FLUSH_FN = 292,
    WRITECHAR = 293,
    READCHAR = 294,
    UNION = 295,
    INTERSECT = 296,
    SETDIFF = 297,
    SETEQUAL = 298,
    TABLE = 299,
    SETCLASS = 300,
    NEW_S4 = 301,
    IS_S4 = 302,
    SLOT = 303,
    SLOTNAMES = 304,
    UNNAME = 305,
    WHICH_MIN = 306,
    WHICH_MAX = 307,
    WITHVISIBLE = 308,
    SYSTEM = 309,
    WRITEBIN = 310,
    READBIN = 311,
    URL_FN = 312,
    DIM_ASSIGN = 313,
    STORAGE_MODE_ASSIGN = 314,
    AS_LIST = 315,
    BODY_FN = 316,
    SUMMARY_FN = 317,
    MATRIX_MULT = 318,
    CROSSPROD = 319,
    TCROSSPROD = 320,
    MAXCOL = 321,
    IDIV = 322,
    NROW_FN = 323,
    NCOL_FN = 324,
    SYS_GETPID = 325,
    OLSONNAMES = 326,
    IQR_FN = 327,
    SYS_CHMOD = 328,
    FILE_INFO = 329,
    SYS_GETLOCALE = 330,
    SYS_SETLOCALE = 331,
    NZCHAR = 332,
    AT_OP = 333,
    AT_ASSIGN = 334,
    SYS_INFO = 335,
    SYS_TIME = 336,
    SYS_DATE = 337,
    SYS_WHICH = 338,
    FLOOR = 339,
    CEILING = 340,
    TRUNC = 341,
    ROUND = 342,
    SIGNIF = 343,
    EXPM1 = 344,
    LOG1P = 345,
    ACOSH = 346,
    ASINH = 347,
    ATANH = 348,
    COSPI = 349,
    SINPI = 350,
    TANPI = 351,
    ANYNA = 352,
    SYS_LOCALECONV = 353,
    AGREP = 354,
    AGREPL = 355,
    APPLY = 356,
    AS_ENVIRONMENT = 357,
    AS_CALL = 358,
    ENC2NATIVE = 359,
    ENC2UTF8 = 360,
    SEARCH_FN = 361,
    AS_FACTOR = 362,
    AS_ORDERED = 363,
    ADDNA = 364,
    APERM = 365,
    ADDMARGINS = 366,
    DOT_SUBSET = 367,
    DOT_SUBSET2 = 368,
    ASPLIT = 369,
    ATTACH = 370,
    DETACH = 371,
    POS_TO_ENV = 372,
    DOT_CLASS2 = 373,
    GC_TIME = 374,
    AVE = 375,
    BACKSOLVE = 376,
    BQUOTE = 377,
    CALL_FN = 378,
    CHAR_TO_RAW = 379,
    CHARMATCH = 380,
    CUMSUM = 381,
    CUMPROD = 382,
    CUMMIN = 383,
    CUMMAX = 384,
    COMMENT_FN = 385,
    COMMENT_ASSIGN = 386,
    COMPLETE_CASES = 387,
    COLSUMS = 388,
    ROWSUMS = 389,
    COLMEANS = 390,
    ROWMEANS = 391,
    DCAUCHY = 392,
    DCHISQ = 393,
    DEXP = 394,
    CUT = 395,
    DATE_FN = 396,
    CAPABILITIES = 397,
    BROWSER_FN = 399,
    DGAMMA = 400,
    DGEOM = 401,
    DNBINOM = 402,
    DIFF = 403,
    DIAG = 404,
    DO_CALL = 405,
    DWEIBULL = 406,
    DROP_FN = 407,
    DROPLEVELS = 408,
    DUPLICATED = 409,
    ANYDUPLICATED = 410,
    DIR_EXISTS = 411,
    FILE_CREATE = 412,
    FILE_ACCESS = 413,
    ENVIRONMENT_ASSIGN = 414,
    FORCEANDCALL = 415,
    DECLARE = 416,
    PRIMTRACE = 417,
    PRIMUNTRACE = 418,
    STANDARDGENERIC = 419,
    DMULTINOM = 420,
    DOTS_LENGTH = 421,
    DOTS_NAMES = 422,
    DOTS_ELT = 423,
    IS_DATA_FRAME = 424,
    FILE_APPEND = 425,
    FILE_LINK = 426,
    FILE_SYMLINK = 427,
    SYS_READLINK = 428,
    FILE_SIZE = 429,
    FILE_MTIME = 430,
    GL = 431,
    HEAD_FN = 432,
    TAIL_FN = 433,
    // Former interaction slot 434 is reserved. GNU defines it in base R.
    GCINFO = 435,
    GCTORTURE = 436,
    GCTORTURE2 = 437,
    IS_FINITE = 438,
    IS_INFINITE = 439,
    IS_NAN = 440,
    IS_VECTOR = 441,
    IS_LOADED = 442,
    L10N_INFO = 443,
    CSTACK_INFO = 444,
    EXTSOFTVERSION = 445,
    LIST_FILES = 446,
    MEMORY_PROFILE = 447,
    ENV_IS_LOCKED = 448,
    LOCK_BINDING = 449,
    BINDING_IS_LOCKED = 450,
    UNLOCK_BINDING = 451,
    LOCK_ENVIRONMENT = 452,
    MAKE_ACTIVE_BINDING = 453,
    BINDING_IS_ACTIVE = 454,
    SYS_UMASK = 455,
    NORMALIZE_PATH = 456,
    OLDCLASS = 457,
    OLDCLASS_ASSIGN = 458,
    IS_OBJECT = 459,
    PAIRLIST_CTOR = 460,
    AS_PAIRLIST = 461,
    ON_EXIT = 463,
    IS_S4_TEST = 464,
    NARGS = 465,
    SYS_NFRAME = 466,
    SYS_CALL = 467,
    SYS_FRAME = 468,
    SYS_FUNCTION = 469,
    PARENT_FRAME = 470,
    IS_FUNCTION = 471,
    METHODS = 472,
    PAR = 473,
    LAYOUT = 474,
    FORMAT_DF = 475,
    LIB_PATHS = 476,
    FIND_PACKAGE = 477,
    SYSTEM_FILE = 478,
    FORMAT_INFO = 479,
    PCAUCHY = 480,
    QCAUCHY = 481,
    PCHISQ = 482,
    QCHISQ = 483,
    PEXP = 484,
    QEXP = 485,
    PGAMMA = 486,
    QGAMMA = 487,
    PGEOM = 488,
    QGEOM = 489,
    PNBINOM = 490,
    QNBINOM = 491,
    PWEIBULL = 492,
    QWEIBULL = 493,
    RANGE_FN = 494,
    PMIN = 495,
    PMAX = 496,
    PMATCH = 497,
    PROP_TABLE = 498,
    ROW_FN = 499,
    COL_FN = 500,
    RELEVEL = 501,
    SEARCHPATHS = 502,
    PATH_EXPAND = 503,
    PCRE_CONFIG = 504,
    RAWTOCHAR = 505,
    PTUKEY = 507,
    QPOIS = 508,
    QBINOM = 509,
    DUNIF = 510,
    PUNIF = 511,
    QUNIF = 512,
    SIGN = 513,
    SEQ_ALONG = 514,
    SEQ_INT = 515,
    SCAN = 516,
    SINGLE = 517,
    SINK = 518,
    SINK_NUMBER = 519,
    SORT_LIST = 520,
    SOURCE = 521,
    SYS_SOURCE = 522,
    SPLIT = 523,
    SWITCH = 524,
    SUPPRESS_MESSAGES = 525,
    STRWRAP = 526,
    XTFRM = 527,
    CACHE_CLASS = 528,
    STARTSWITH = 529,
    ENDSWITH = 530,
    TOUPPER = 531,
    TOLOWER = 532,
    CHARTR = 533,
    TRIMWS = 534,
    TABULATE = 535,
    SYSTEM2 = 536,
    LENGTHS = 538,
    WRITE_TABLE = 539,
    WRITE_CSV2 = 540,
    SAVE_RDS = 542,
    READ_RDS = 543,
    WITH_RESTARTS = 544,
    INVOKE_RESTART = 545,
    TRY_INVOKE_RESTART = 546,
    FIND_RESTART = 547,
    COMPUTE_RESTARTS = 548,
    IS_RESTART = 549,
    RESTART_DESCRIPTION = 550,
    WITH_CALLING_HANDLERS = 551,
    NS_GET = 552,
    NS_GET3 = 553,
    LIBRARY = 554,
    REQUIRE = 555,
    DATA_FN = 556,
    PLOT_NEW = 557,
    PLOT_WINDOW = 558,
    LINES_FN = 559,
    RECT_FN = 560,
    POINTS_FN = 561,
    TEXT_FN = 562,
    PRETTY_FN = 563,
    AXIS_FN = 566,
    BOX_FN = 567,
    PLOT_FN = 568,
    TITLE_FN = 569,
    SEGMENTS_FN = 570,
    ABLINE_FN = 571,
    POLYGON_FN = 572,
    LOG10 = 580,
    LOG2 = 581,
    TAN = 582,
    ASIN = 583,
    ACOS = 584,
    ATAN = 585,
    ATAN2 = 586,
    GAMMAFN = 587,
    LGAMMAFN = 588,
    DIGAMMA = 589,
    TRIGAMMA = 590,
    FACTORIAL = 591,
    LFACTORIAL = 592,
    BETA = 593,
    LBETA = 594,
    CHOOSE = 595,
    LCHOOSE = 596,
    STRSPLIT = 597,
    TRANSPOSE = 598,
    IS_MATRIX = 599,
    AS_MATRIX = 600,
    SET_SEED = 601,
    RUNIF = 602,
    RNORM = 603,
    FILTER_FN = 604,
    MAPPLY = 606,
    VAR_COV = 607,
    COR_FN = 608,
    QUANTILE = 609,
    MAD = 610,
    WEIGHTED_MEAN = 611,
    MAP_FN = 612,
    NEGATE = 613,
    EXPAND_GRID = 614,
    FINDINTERVAL = 615,
    MAKE_NAMES = 616,
    MAKE_UNIQUE = 617,
    RBINOM = 618,
    RPOIS = 619,
    RGAMMA = 620,
    REXP = 621,
    RBETA = 622,
    RCHISQ = 623,
    RT = 624,
    RF_DIST = 625,
    RLNORM = 626,
    RLOGIS = 627,
    RCAUCHY = 628,
    RGEOM = 629,
    RWEIBULL = 630,
    RNBINOM = 631,
    RHYPER = 632,
    TRANSFORM = 634,
    WITHIN = 635,
    AS_DATA_FRAME = 636,
    MERGE_DF = 637,
    ABBREVIATE = 638,
    FORMATC = 639,
    RGB_FN = 640,
    MTEXT = 641,
    HSV_FN = 642,
    RAINBOW = 643,
    HEAT_COLORS = 644,
    TERRAIN_COLORS = 645,
    TOPO_COLORS = 646,
    CM_COLORS = 647,
    GRAY_FN = 648,
    GREY_FN = 649,
    COLORS_FN = 650,
    COLOURS_FN = 651,
    COL2RGB = 652,
    PALETTE_FN = 653,
    HCL_FN = 654,
    ADJUSTCOLOR = 655,
    ARROWS_FN = 656,
    RGB2HSV = 657,
    HIST = 658,
    STEM = 659,
    BARPLOT = 660,
    FIVENUM = 661,
    BOXPLOT_STATS = 662,
    BOXPLOT = 663,
    CURVE_FN = 664,
    MATPLOT = 665,
    SVG_FN = 666,
    DEV_OFF = 667,
    DEV_CUR = 668,
    PIE_FN = 669,
    STRIPCHART = 670,
    DOTCHART = 671,
    PRETTYNUM = 672,
    SYSTEM_TIME = 673,
    DENSITY_FN = 674,
    GRID_FN = 675,
    RUG_FN = 676,
    PNG_FN = 677,
    LOCAL_FN = 678,
    CONDITION_CALL = 679,
    EXTERNAL_GRAPHICS = 680,
    IS_GENERIC = 681,
    PUSH_BACK_LENGTH = 682,
    SUBSET2_ASSIGN = 683,
    RNGKIND = 684,
    SOLVE_FN = 685,
    RCOND_FN = 686,
    LOESS_FN = 687,
    PREDICT_FN = 688,
    PSIGAMMA = 689,
    GRCONVERTX = 564,
    GRCONVERTY = 565,
    PRINT_DEFERRED_WARNINGS = 167,
    /// Directory construction and listing.
    DIR_CREATE = 153,
    LIST_DIRS = 154,
    BASENAME = 155,
    /// Pattern matching — the pure-Rust regex surface.
    GREPL = 147,
    GREP = 148,
    REGEXPR = 149,
    /// Matrix construction and dimension introspection.
    MATRIX = 100,
    DIM = 101,
    NROW = 102,
    NCOL = 103,
    /// Attribute access — names getter and replacement, dollar extraction.
    NAMES = 69,
    NAMES_ASSIGN = 70,
    DOLLAR = 71,
    /// Vector constructors — numeric/integer/logical of length n.
    NUMERIC = 66,
    INTEGER_CTOR = 67,
    LOGICAL_CTOR = 68,
    NCHAR = 62,
    PRINT = 63,
    EXP = 55,
    LOG = 56,
    ABS = 57,
    /// serialize(object, connection) — RBG1 binary graph encoding exactly
    /// as the pure-world format arranges.
    SERIALIZE = 690,
    /// unserialize(connection) — RBG1 decode with GNU's connection typing.
    UNSERIALIZE = 691,
    /// gc() — trigger collection, invisible stats exactly as GNU.
    GC_FN = 693,
    /// rawConnection(object, open) — raw-vector-backed connection.
    RAWCONNECTION = 692,
    ASNAMESPACE = 694,
    /// grepRaw(pattern, x) — byte-oriented pattern matching exactly as
    /// GNU's grep.c arranges positions over raw payloads.
    GREPRAW = 783,
    FFT = 696,
    POLYROOT = 697,
    MATCHARG = 698,
    CHAREXPAND = 699,
    DATAMATRIX = 700,
    LOWESS = 701,
    LIST2ENV = 704,
    PDF_FN = 705,
    MATCHCALL = 706,
    AS_NAME = 707,
    VALIDOBJECT = 708,
    STRPTIME = 709,
    AS_POSIXLT = 711,
    PANSARI = 715,
    ARIMA_LIKE = 716,
    GETQ0 = 717,
    KALMAN_LIKE = 718,
    KALMAN_FORE = 719,
    KALMAN_SMOOTH = 720,
    STL_FIT = 721,
    FFT_C = 722,
    RSMIRNOV = 723,
    GETWD = 724,
    SETWD = 725,
    C_PKG_DEP_SCAN = 726,
    DOT_CALL = 727,
    R2DTABLE = 728,
    PARENT_ENV_SET = 729,
    EIGEN_GENERAL = 730,
    QR_FACTOR = 731,
    QR_APPLY = 732,
    SVD_FACTOR = 733,
    LOGLIN_FIT = 734,
    NLM_FIT = 735,
    SPLINE_FIT = 736,
    SPLINE_EVAL = 737,
    BESSEL_J = 738,
    BESSEL_I = 775,
    BESSEL_K = 776,
    BESSEL_Y = 777,
    /// GNU internal getAllConnections() — the ascending integer connection-table keys.
    GET_ALL_CONNECTIONS = 778,
    /// GNU internal getConnection(what) — re materialize one live table entry.
    GET_CONNECTION = 779,
    VALIDUTF8 = 739,
    VALIDENC = 740,
    ENCODING_FN = 741,
    ENCODING_ASSIGN = 742,
    SYS_PARENT = 743,
    LBFGSB_FIT = 744,
    ARIMA0_EVAL = 745,
    /// rawConnectionValue(con) — snapshot of an open writable raw connection.
    RAWCONNECTION_VALUE = 746,
    /// GNU's three standard terminal connections — internal-only zero-argument entries.
    STDIN_CONN = 747,
    STDOUT_CONN = 748,
    STDERR_CONN = 749,
    /// pipe(description, open, encoding) — command-backed connection construction.
    PIPE_FN = 750,
    /// GNU's cheap typeof predicates.
    IS_SYMBOL = 751,
    IS_EXPRESSION = 752,
    IS_LANGUAGE = 753,
    IS_PAIRLIST = 754,
    IS_SINGLE = 755,
    INTERACTIVE = 756,
    IS_ATOMIC = 757,
    IS_RECURSIVE = 758,
    /// Foreign-interface entries whose pure build diagnoses missing native routines.
    DOT_C = 759,
    DOT_FORTRAN = 760,
    DOT_EXTERNAL = 761,
    DOT_EXTERNAL2 = 762,
    /// Memory-tracing entries — no-op identity shapes without memory profiling.
    TRACEMEM = 763,
    RETRACEMEM = 764,
    UNTRACEMEM = 765,
    /// GNU's internal-only sort machinery entries. These resolve through
    /// .Internal's table without becoming user-materializable base primitives.
    SORTED_FPASS = 766,
    QSORT = 767,
    PSORT = 768,
    RADIXSORT = 769,
    WRAP_META = 770,
    /// Pure-runtime namespace loader/attachment internals. They are reached
    /// through base closures and .Internal exactly as GNU's namespace mechanism
    /// arranges; none is a user-materializable primitive.
    RPORT_LOADNAMESPACE = 771,
    RPORT_ATTACHNAMESPACE = 772,
    RPORT_LOADEDNAMESPACES = 773,
    RPORT_ISNAMESPACELOADED = 774,
    SEEK_CONNECTION = 780,
    IS_SEEKABLE = 781,
    SUMMARY_CONNECTION = 782,
    ALIST = 695,
    /// GNU's internal-only islistfactor entry — reachable through .Internal's
    /// table exactly as apply.c arranges, never bound as a baseenv primitive.
    ISLISTFACTOR = 9001,

    /// GNU's internal-only substr replacement entry — the replacement form is
    /// reachable through .Internal exactly as character.c arranges.
    SUBSTR_ASSIGN = 9002,
    /// GNU's internal-only bincode entry — cut's .bincode closure reaches it
    /// through .Internal exactly as util.c arranges.
    BINCODE = 9003,
    /// GNU's internal-only rowsum entries — rowsum.default/data.frame reach
    /// them through .Internal exactly as unique.c arranges.
    ROWSUM_MATRIX = 9004,
    ROWSUM_DF = 9005,
    /// GNU's internal-only print.default entry exactly as print.c arranges —
    /// the closure passes x, the argument pairlist, and the missingness vector.
    PRINT_DEFAULT_INTERNAL = 9006,

    /// Hidden baked-package lazy-database fetch entry. This primitive is never
    /// bound in baseenv or exposed through .Internal: lazy promise call heads
    /// carry the primitive object directly, exactly to make user shadowing
    /// impossible.
    LAZY_PACKAGE_VARIABLE = 9007,
    CUMVAR = 9008,
    /// GNU reg.finalizer(e, f, onexit) — weakref-backed object finalizer registration.
    REG_FINALIZER = 9009,
    /// GNU's internal-only .dfltStop entry — the default stop handler
    /// signals the carried message with the carried call exactly as
    /// errors.c arranges, a NULL call settling the bare rendering.
    DFLTSTOP = 9010,
    /// GNU's internal-only file.choose entry — the interactive file
    /// dialog can never complete headlessly, erroring the cancellation
    /// exactly as platform.c arranges.
    FILE_CHOOSE = 9011,
    RPORT_PACKAGE_VERSION = 9012,
    ICONV = 9013,
    RASTER_IMAGE = 9020,
    /// grDevices postscript() device constructor.
    POSTSCRIPT_FN = 9021,
    /// GNU's internal-only gzcon connection wrapper.
    GZCON = 9022,
    /// GNU's unCfillPOSIXlt primitive — the POSIXlt component-fill helper
    /// recycling every component to the common length and answering the
    /// unclassed list exactly as datetime.c's balancePOSIXlt fill arranges.
    UNCFILL_POSIXLT = 9023,
    /// GNU's internal-only env2list entry — environment materialization
    /// with all.names/sorted filtering exactly as envir.c arranges.
    ENV2LIST = 9024,
    /// grDevices dev.set(which) — device selection over the numbered
    /// device table exactly as devices.c selectDevice arranges.
    DEV_SET = 9025,
    /// grDevices dev.list() — the open file-device numbers named by
    /// driver, NULL when only the null device remains.
    DEV_LIST = 9026,
    /// grDevices dev.next(which) — GNU's forward wrap scan.
    DEV_NEXT = 9027,
    /// grDevices dev.prev(which) — GNU's backward wrap scan.
    DEV_PREV = 9028,
    /// Compressed file connection constructors reached through their base
    /// closures' .Internal calls exactly as connections.c arranges.
    GZFILE = 9029,
    BZFILE = 9030,
    XZFILE = 9031,
    /// GNU's internal-only in-memory compression codecs.
    MEM_COMPRESS = 9032,
    MEM_DECOMPRESS = 9033,
    /// GNU's internal-only args() entry — closure argument-display shell
    /// construction exactly as builtin.c arranges.
    ARGS = 9034,
    /// GNU's internal UTF-8 decode/encode entries from raw.c, reached
    /// through their base wrappers exactly as .Internal arranges.
    UTF8TOINT = 9035,
    INTTOUTF8 = 9036,
    /// GNU's Exec/Tailcall tail-position evaluation primitives.
    EXEC = 9037,
    TAILCALL = 9038,
    /// GNU's lazy-load database fetch primitive.
    LAZYLOADDBFETCH = 9039,
    /// GNU's methods-dispatch state primitive.
    IS_METHODS_DISPATCH_ON = 9040,
    /// GNU's internal inspection hooks (inspect.c).
    REFCNT = 9041,
    ADDRESS = 9042,
    NAMED = 9043,
    INSPECT = 9044,
    /// GNU's returnValue() internal hook for on.exit() handlers.
    RETURN_VALUE = 9045,
    /// GNU's sys.on.exit() internal hook.
    SYS_ON_EXIT = 9046,
    /// GNU's .Internal(traceback(skip)).
    TRACEBACK_INTERNAL = 9047,
    /// GNU's top-level task callback hooks.
    ADD_TASK_CALLBACK = 9048,
    REMOVE_TASK_CALLBACK = 9049,
    GET_TASK_CALLBACK_NAMES = 9050,
    ACTIVE_BINDING_FUNCTION = 9051,
}

impl PrimitiveId {
    // GNU eval.c MAKEPROM skips evaluation for SPECIALSXP. CALL then passes
    // CDR(call) to the special form. Use the resolved primitive identity, not
    // the source name: a package or user may have rebound it between calls.
    // The list is the primitive SPECIALSXP set of the pinned GNU base namespace.
    pub fn is_special(self) -> bool {
        matches!(
            self,
            NS_GET
                | NS_GET3
                | INTERNAL
                | SUBSET
                | EXTRACT
                | SUBSET2_ASSIGN
                | SUBSET_ASSIGN
                | BRACE
                | AT_OP
                | AT_ASSIGN
                | SHORT_AND
                | ASSIGN
                | SUPERASSIGN
                | SHORT_OR
                | TILDE
                | DOLLAR
                | DOLLAR_ASSIGN
                | BREAK
                | CALL_FN
                | DECLARE
                | EXEC
                | EXPRESSION_FN
                | FOR
                | FORCEANDCALL
                | FUNCTION
                | IF
                | LOG
                | MISSING_FN
                | NEXT
                | ON_EXIT
                | QUOTE
                | REP
                | REPEAT
                | RETURN
                | ROUND
                | SIGNIF
                | SUBSTITUTE_FN
                | SWITCH
                | TAILCALL
                | USEMETHOD
                | WHILE
        )
    }

    /// GNU reports the resolved function's SEXP type even through aliases.
    pub fn type_name(self) -> &'static str {
        if self.is_special() {
            "special"
        } else {
            "builtin"
        }
    }

    /// GNU builtin/special identity. R-level wrappers implemented natively
    /// here still contribute closure frames to GNU's concise traceback.
    pub fn is_gnu_primitive(self) -> bool {
        matches!(
            self,
            ABS | ACOS
                | ACOSH
                | ADD
                | ALL
                | AND
                | ANY
                | ANYNA
                | ARG_C
                | ASIN
                | ASINH
                | ASSIGN
                | AS_CALL
                | AS_CHARACTER
                | AS_COMPLEX
                | AS_ENVIRONMENT
                | AS_INTEGER
                | AS_LOGICAL
                | AS_NUMERIC
                | AS_RAW
                | ATAN
                | ATANH
                | ATTR
                | ATTRIBUTES
                | ATTRIBUTES_ASSIGN
                | ATTR_ASSIGN
                | AT_ASSIGN
                | AT_OP
                | BASEENV
                | BRACE
                | BREAK
                | BROWSER_FN
                | CACHE_CLASS
                | CALL_FN
                | CEILING
                | CLASS
                | CLASS_ASSIGN
                | COLON
                | CONCAT
                | CONJ_C
                | COS
                | COSH
                | COSPI
                | CROSSPROD
                | CUMMAX
                | CUMMIN
                | CUMPROD
                | CUMSUM
                | CUMVAR
                | DECLARE
                | DIGAMMA
                | DIM
                | DIMNAMES
                | DIMNAMES_ASSIGN
                | DIM_ASSIGN
                | DIV
                | DOLLAR
                | DOLLAR_ASSIGN
                | DOTS_ELT
                | DOTS_LENGTH
                | DOTS_NAMES
                | DOT_C
                | DOT_CALL
                | DOT_CLASS2
                | DOT_EXTERNAL
                | DOT_EXTERNAL2
                | DOT_FORTRAN
                | DOT_SUBSET
                | DOT_SUBSET2
                | EMPTYENV
                | ENC2NATIVE
                | ENC2UTF8
                | ENVIRONMENT_ASSIGN
                | EQ
                | EXEC
                | EXP
                | EXPM1
                | EXPRESSION_FN
                | EXTERNAL_GRAPHICS
                | EXTRACT
                | FLOOR
                | FOR
                | FORCEANDCALL
                | FUNCTION
                | GAMMAFN
                | GC_TIME
                | GE
                | GLOBALENV
                | GT
                | IDIV
                | IF
                | IM_C
                | INTERACTIVE
                | INTERNAL
                | INVISIBLE
                | IS_ARRAY
                | IS_ATOMIC
                | IS_CALL
                | IS_CHARACTER_FN
                | IS_COMPLEX
                | IS_DOUBLE_FN
                | IS_ENVIRONMENT
                | IS_EXPRESSION
                | IS_FINITE
                | IS_FUNCTION
                | IS_INFINITE
                | IS_INTEGER_FN
                | IS_LANGUAGE
                | IS_LIST
                | IS_LOGICAL_FN
                | IS_MATRIX
                | IS_METHODS_DISPATCH_ON
                | IS_NA
                | IS_NAN
                | IS_NULL
                | IS_NUMERIC_FN
                | IS_OBJECT
                | IS_PAIRLIST
                | IS_RAW
                | IS_RECURSIVE
                | IS_S4_TEST
                | IS_SINGLE
                | IS_SYMBOL
                | LAZYLOADDBFETCH
                | LE
                | LENGTH
                | LENGTH_ASSIGN
                | LEVELS_ASSIGN
                | LGAMMAFN
                | LIST
                | LOG
                | LOG10
                | LOG1P
                | LOG2
                | LT
                | MATRIX_MULT
                | MAX
                | MIN
                | MISSING_FN
                | MOD
                | MOD_C
                | MUL
                | NAMES
                | NAMES_ASSIGN
                | NARGS
                | NE
                | NEXT
                | NOT
                | NS_GET
                | NS_GET3
                | NZCHAR
                | OLDCLASS
                | OLDCLASS_ASSIGN
                | ON_EXIT
                | OR
                | PAREN
                | POS_TO_ENV
                | POW
                | PRIMITIVE_FN
                | PRIMTRACE
                | PRIMUNTRACE
                | PROC_TIME
                | PROD
                | QUOTE
                | RANGE_FN
                | REP
                | REPEAT
                | RETRACEMEM
                | RETURN
                | RE_C
                | ROUND
                | SEQ_ALONG
                | SEQ_INT
                | SEQ_LEN
                | SHORT_AND
                | SHORT_OR
                | SIGN
                | SIGNIF
                | SIN
                | SINH
                | SINPI
                | SQRT
                | STANDARDGENERIC
                | STORAGE_MODE_ASSIGN
                | SUB
                | SUBSET
                | SUBSET2_ASSIGN
                | SUBSET_ASSIGN
                | SUBSTITUTE_FN
                | SUM
                | SUPERASSIGN
                | SWITCH
                | TAILCALL
                | TAN
                | TANH_F
                | TANPI
                | TCROSSPROD
                | TILDE
                | TRACEMEM
                | TRIGAMMA
                | TRUNC
                | UNCFILL_POSIXLT
                | UNCLASS
                | UNTRACEMEM
                | USEMETHOD
                | WHILE
                | XTFRM
        )
    }
}
