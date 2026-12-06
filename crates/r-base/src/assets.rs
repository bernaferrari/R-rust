//! The pinned baked-package assets exactly as the pure world carries
//! them — the R-level namespace sources, the export manifests, and the
//! package DESCRIPTION inventory. The bootstrap logic in the runtime
//! crate consumes these tables; the bytes live here because include_str
//! is compile-time crate-local.

/// The R-level namespace sources evaluated into their package
/// environments at bootstrap — GNU's base/utils R-layer functions
/// exactly as the package sources define them.
pub const RLEVEL_SOURCES: &[(&str, &str)] = &[
    ("base", include_str!(concat!(env!("OUT_DIR"), "/base.R"))),
    ("stats", include_str!(concat!(env!("OUT_DIR"), "/stats.R"))),
    // The rehomed byte-cut fragments and the older hand-maintained utils
    // additions both belong to the utils namespace. They remain separate
    // entries because the latter has not yet been split into byte-cut files.
    (
        "utils",
        include_str!(concat!(env!("OUT_DIR"), "/utils-fragments.R")),
    ),
    ("utils", include_str!("assets/rlevel/utils.R")),
    (
        "grDevices",
        include_str!(concat!(env!("OUT_DIR"), "/grDevices.R")),
    ),
    (
        "methods",
        include_str!(concat!(env!("OUT_DIR"), "/methods.R")),
    ),
    ("compiler", include_str!("assets/rlevel/compiler.R")),
    ("tools", include_str!("assets/rlevel/tools.R")),
];

/// The pinned baked-package export manifests, gzipped rds exactly as
/// the pinned metadata declares them.
pub const PACKAGE_EXPORTS: &[(&str, &[u8])] = &[
    ("stats", include_bytes!("assets/packages/stats/exports.rds")),
    ("utils", include_bytes!("assets/packages/utils/exports.rds")),
    (
        "graphics",
        include_bytes!("assets/packages/graphics/exports.rds"),
    ),
    (
        "grDevices",
        include_bytes!("assets/packages/grDevices/exports.rds"),
    ),
    (
        "stats4",
        include_bytes!("assets/packages/stats4/exports.rds"),
    ),
    ("tools", include_bytes!("assets/packages/tools/exports.rds")),
    ("methods", include_bytes!("assets/methods/exports.rds")),
];

/// The baked package set exactly as the pinned assets carry it — the
/// base-package inventory GNU R installs, minus the internal compiler
/// assets that never surface as a user package.
pub const BAKED_PACKAGES: &[(&str, &str)] = &[
    ("datasets", include_str!("assets/datasets/DESCRIPTION")),
    ("methods", include_str!("assets/methods/DESCRIPTION")),
    ("stats", include_str!("assets/packages/stats/DESCRIPTION")),
    ("utils", include_str!("assets/packages/utils/DESCRIPTION")),
    (
        "graphics",
        include_str!("assets/packages/graphics/DESCRIPTION"),
    ),
    (
        "grDevices",
        include_str!("assets/packages/grDevices/DESCRIPTION"),
    ),
    ("stats4", include_str!("assets/packages/stats4/DESCRIPTION")),
    ("tools", include_str!("assets/packages/tools/DESCRIPTION")),
    (
        "splines",
        include_str!("assets/packages/splines/DESCRIPTION"),
    ),
];

/// The synthetic library root backing installed base-package resources.
/// GNU installs those packages as real files below its system library;
/// the pure world carries the same resource bytes pinned in the binary
/// and exposes them through the session filesystem at this stable root.
pub const BAKED_LIBRARY_ROOT: &str = "/rport/builtin-library";

/// The synthetic R installation root R.home() reports. GNU's installation
/// tree is real host storage; rport carries the small resource slice the
/// regression corpus reads as pinned bytes in the session filesystem.
pub const R_HOME_ROOT: &str = "/rport/R";

/// Byte resources below [`R_HOME_ROOT`]. COPYING is GNU R's exact installed
/// copy (byte-identical to this repository's license file); the texmf entries
/// carry the directory shape whose recursive listing reg-tests-1b validates.
pub const R_HOME_FILES: &[(&str, &[u8])] = &[
    ("doc/COPYING", include_bytes!("../../../COPYING")),
    (
        "share/texmf/bibtex/bib/Rd.bib",
        b"% rport resident texmf bibliography directory\n",
    ),
    (
        "share/texmf/bibtex/bst/Rd.bst",
        b"% rport resident texmf bibliography style directory\n",
    ),
    (
        "share/texmf/tex/latex/Rd.sty",
        b"% rport resident texmf latex directory\n",
    ),
    (
        "share/Rd/macros/system.Rd",
        include_bytes!("assets/share/Rd/macros/system.Rd"),
    ),
];

/// Non-DESCRIPTION package resources carried byte-for-byte from GNU's
/// installed package tree. `(package, resource path, bytes)` — the first
/// consumer is reg-tests-1b.R's `system.file("data/morley.tab")` probe,
/// but keeping the resource-relative path here preserves the installed
/// tree shape rather than baking in a one-off lookup.
pub const BAKED_PACKAGE_FILES: &[(&str, &str, &[u8])] = &[
    (
        "base",
        "DESCRIPTION",
        include_bytes!("assets/packages/base/DESCRIPTION"),
    ),
    (
        "base",
        "demo/error.catching.R",
        include_bytes!("assets/packages/base/demo/error.catching.R"),
    ),
    (
        "base",
        "demo/is.things.R",
        include_bytes!("assets/packages/base/demo/is.things.R"),
    ),
    (
        "base",
        "demo/recursion.R",
        include_bytes!("assets/packages/base/demo/recursion.R"),
    ),
    (
        "base",
        "demo/scoping.R",
        include_bytes!("assets/packages/base/demo/scoping.R"),
    ),
    (
        "datasets",
        "data/morley.tab",
        include_bytes!("assets/datasets/data/morley.tab"),
    ),
    (
        "graphics",
        "demo/graphics.R",
        include_bytes!("assets/packages/graphics/demo/graphics.R"),
    ),
    (
        "graphics",
        "demo/Hershey.R",
        include_bytes!("assets/packages/graphics/demo/Hershey.R"),
    ),
    (
        "graphics",
        "demo/image.R",
        include_bytes!("assets/packages/graphics/demo/image.R"),
    ),
    (
        "graphics",
        "demo/Japanese.R",
        include_bytes!("assets/packages/graphics/demo/Japanese.R"),
    ),
    (
        "graphics",
        "demo/persp.R",
        include_bytes!("assets/packages/graphics/demo/persp.R"),
    ),
    (
        "graphics",
        "demo/plotmath.R",
        include_bytes!("assets/packages/graphics/demo/plotmath.R"),
    ),
    (
        "graphics",
        "help/examples.index",
        include_bytes!("assets/packages/graphics/examples.index"),
    ),
    (
        "graphics",
        "help/examples.data",
        include_bytes!("assets/packages/graphics/examples.data"),
    ),
    (
        "grDevices",
        "help/examples.index",
        include_bytes!("assets/packages/grDevices/examples.index"),
    ),
    (
        "grDevices",
        "help/examples.data",
        include_bytes!("assets/packages/grDevices/examples.data"),
    ),
    (
        "methods",
        "help/examples.index",
        include_bytes!("assets/methods/examples.index"),
    ),
    (
        "methods",
        "help/examples.data",
        include_bytes!("assets/methods/examples.data"),
    ),
    (
        "splines",
        "NAMESPACE",
        include_bytes!("assets/packages/splines/NAMESPACE"),
    ),
    (
        "splines",
        "R/splineClasses.R",
        include_bytes!("assets/packages/splines/R/splineClasses.R"),
    ),
    (
        "splines",
        "R/splines.R",
        include_bytes!("assets/packages/splines/R/splines.R"),
    ),
    (
        "splines",
        "R/zzz.R",
        include_bytes!("assets/packages/splines/R/zzz.R"),
    ),
    (
        "stats",
        "demo/glm.vr.R",
        include_bytes!("assets/packages/stats/demo/glm.vr.R"),
    ),
    (
        "stats",
        "demo/lm.glm.R",
        include_bytes!("assets/packages/stats/demo/lm.glm.R"),
    ),
    (
        "stats",
        "demo/nlm.R",
        include_bytes!("assets/packages/stats/demo/nlm.R"),
    ),
    (
        "stats",
        "demo/smooth.R",
        include_bytes!("assets/packages/stats/demo/smooth.R"),
    ),
    (
        "stats",
        "help/examples.index",
        include_bytes!("assets/packages/stats/examples.index"),
    ),
    (
        "stats",
        "help/examples.data",
        include_bytes!("assets/packages/stats/examples.data"),
    ),
    (
        "stats4",
        "help/examples.index",
        include_bytes!("assets/packages/stats4/examples.index"),
    ),
    (
        "stats4",
        "help/examples.data",
        include_bytes!("assets/packages/stats4/examples.data"),
    ),
    (
        "tools",
        "help/examples.index",
        include_bytes!("assets/packages/tools/examples.index"),
    ),
    (
        "tools",
        "help/examples.data",
        include_bytes!("assets/packages/tools/examples.data"),
    ),
    (
        "utils",
        "Sweave/Sweave-test-1.Rnw",
        include_bytes!("assets/packages/utils/Sweave/Sweave-test-1.Rnw"),
    ),
    (
        "utils",
        "help/examples.index",
        include_bytes!("assets/packages/utils/examples.index"),
    ),
    (
        "utils",
        "help/examples.data",
        include_bytes!("assets/packages/utils/examples.data"),
    ),
];
