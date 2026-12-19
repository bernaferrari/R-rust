//! The pinned baked-package assets exactly as the pure world carries
//! them — the R-level namespace sources, the export manifests, and the
//! package DESCRIPTION inventory. The bootstrap logic in the runtime
//! crate consumes these tables; the bytes live here because include_str
//! is compile-time crate-local.

// Bootstrap order is significant. In particular the two utils sources
// share a namespace and later definitions can replace earlier ones.
macro_rules! namespace_sources {
    ($(($package:literal, $file:literal)),+ $(,)?) => {
        /// Sources in namespace installation order, including both utils layers.
        pub const RLEVEL_SOURCES: &[(&str, &str)] = &[
            $(($package, include_str!(concat!(env!("OUT_DIR"), "/", $file)))),+
        ];

        #[cfg(target_arch = "wasm32")]
        const PACKED_SOURCES: &[(&str, &[u8])] = &[
            $(($package, include_bytes!(concat!(env!("OUT_DIR"), "/", $file, ".z")))),+
        ];
    };
}

namespace_sources! {
    ("base", "base.R"),
    ("stats", "stats.R"),
    ("utils", "utils-fragments.R"),
    ("utils", "utils.R"),
    ("grDevices", "grDevices.R"),
    ("methods", "methods.R"),
    ("compiler", "compiler.R"),
    ("tools", "tools.R"),
}

include!(concat!(env!("OUT_DIR"), "/stats_lazy_index.rs"));

#[cfg(target_arch = "wasm32")]
const STATS_EAGER_PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/stats-eager.R.z"));

#[cfg(not(target_arch = "wasm32"))]
const STATS_EAGER_SOURCE: &str = include_str!(concat!(env!("OUT_DIR"), "/stats-eager.R"));

fn stats_full_source() -> &'static str {
    #[cfg(target_arch = "wasm32")]
    {
        use std::io::Read;
        use std::sync::OnceLock;
        static SOURCE: OnceLock<String> = OnceLock::new();
        SOURCE
            .get_or_init(|| {
                let bytes = PACKED_SOURCES
                    .iter()
                    .find_map(|&(pkg, data)| (pkg == "stats").then_some(data))
                    .expect("packed stats.R source");
                let mut source = String::new();
                flate2::read::ZlibDecoder::new(bytes)
                    .read_to_string(&mut source)
                    .expect("built-in stats R source");
                source
            })
            .as_str()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        RLEVEL_SOURCES
            .iter()
            .find_map(|&(pkg, src)| (pkg == "stats").then_some(src))
            .expect("embedded stats.R source")
    }
}

pub(crate) fn stats_lazy_overlay(name: &str) -> Option<&'static str> {
    let idx = STATS_LAZY_BINDINGS
        .binary_search_by_key(&name, |&(sym, _, _)| sym)
        .ok()?;
    let &(_, start, end) = &STATS_LAZY_BINDINGS[idx];
    Some(&stats_full_source()[start..end])
}

pub(crate) fn namespace_sources()
-> impl Iterator<Item = (&'static str, std::borrow::Cow<'static, str>)> {
    #[cfg(target_arch = "wasm32")]
    {
        use std::io::Read;
        PACKED_SOURCES.iter().map(|&(package, bytes)| {
            let compressed = if package == "stats" {
                STATS_EAGER_PACKED
            } else {
                bytes
            };
            let mut source = String::new();
            flate2::read::ZlibDecoder::new(compressed)
                .read_to_string(&mut source)
                .expect("built-in R source");
            #[cfg(not(feature = "browser-analysis-tools"))]
            if package == "base" {
                source.push('\n');
                source.push_str(include_str!("assets/browser_rd.R"));
            }
            (package, source.into())
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    RLEVEL_SOURCES
        .iter()
        .map(|&(package, source)| {
            let text = if package == "stats" {
                STATS_EAGER_SOURCE
            } else {
                source
            };
            (package, text.into())
        })
        .chain(r_core::support::extended::USE_EXTENDED.then_some((
            "base",
            std::borrow::Cow::Borrowed(include_str!("assets/machine_x87.R")),
        )))
}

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

/// Additional package resources carried byte-for-byte from GNU's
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
        "CITATION",
        include_bytes!("assets/packages/base/CITATION"),
    ),
    (
        "base",
        "help/aliases.rds",
        include_bytes!("assets/packages/base/aliases.rds"),
    ),
    // The installed Rd corpus is optional in the browser analysis
    // distribution, which keeps the alias index without full manuals.
    #[cfg(not(all(target_arch = "wasm32", feature = "browser-analysis-tools")))]
    (
        "base",
        if cfg!(target_arch = "wasm32") {
            "help/Rd-lazy.rds"
        } else {
            "help/Rd.rds"
        },
        include_bytes!("assets/packages/base/Rd.rds"),
    ),
    // GNU help searches every loaded namespace by path, including the
    // internal compiler namespace. This does not register package exports.
    (
        "compiler",
        "DESCRIPTION",
        include_bytes!("assets/packages/compiler/DESCRIPTION"),
    ),
    (
        "compiler",
        "help/aliases.rds",
        include_bytes!("assets/packages/compiler/aliases.rds"),
    ),
    (
        "datasets",
        "help/aliases.rds",
        include_bytes!("assets/datasets/aliases.rds"),
    ),
    (
        "grDevices",
        "help/aliases.rds",
        include_bytes!("assets/packages/grDevices/aliases.rds"),
    ),
    (
        "graphics",
        "help/aliases.rds",
        include_bytes!("assets/packages/graphics/aliases.rds"),
    ),
    (
        "methods",
        "help/aliases.rds",
        include_bytes!("assets/methods/aliases.rds"),
    ),
    (
        "splines",
        "help/aliases.rds",
        include_bytes!("assets/packages/splines/aliases.rds"),
    ),
    (
        "stats",
        "help/aliases.rds",
        include_bytes!("assets/packages/stats/aliases.rds"),
    ),
    (
        "stats4",
        "help/aliases.rds",
        include_bytes!("assets/packages/stats4/aliases.rds"),
    ),
    (
        "tools",
        "help/aliases.rds",
        include_bytes!("assets/packages/tools/aliases.rds"),
    ),
    (
        "utils",
        "help/aliases.rds",
        include_bytes!("assets/packages/utils/aliases.rds"),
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
