//! GNU package ownership for primitives whose backing implementation is
//! registered in rport's primitive table. The table is measured against the
//! pinned GNU oracle by scripts/measure_base_ownership.py: these names are
//! present in rport baseenv today, absent from GNU baseenv, and owned by the
//! corresponding package namespace. The primitive registry itself is never
//! narrowed; this inventory only controls baseenv binding placement.

pub const STATS: &[&str] = &[
    "D", "IQR", "addmargins", "aggregate", "ave",
    "complete.cases", "cor", "cov", "dbeta", "dbinom",
    "dcauchy", "dchisq", "density", "deriv", "deriv3",
    "dexp", "df", "dgamma", "dgeom", "dhyper",
    "dmultinom", "dnbinom", "dnorm", "dpois", "dt",
    "dunif", "dweibull", "fft", "fivenum", "loess",
    "lowess", "mad", "median", "na.exclude", "na.omit",
    "pbeta", "pbinom", "pcauchy", "pchisq", "pexp",
    "pf", "pgamma", "pgeom", "phyper", "pnbinom",
    "pnorm", "ppois", "predict", "pt", "ptukey",
    "punif", "pweibull", "qbeta", "qbinom", "qcauchy",
    "qchisq", "qexp", "qf", "qgamma", "qgeom",
    "qhyper", "qnbinom", "qnorm", "qpois", "qt",
    "quantile", "qunif", "qweibull", "rbeta", "rbinom",
    "rcauchy", "rchisq", "relevel", "rexp", "rf",
    "rgamma", "rgeom", "rhyper", "rlnorm", "rlogis",
    "rnbinom", "rnorm", "rpois", "rsmirnov", "rt",
    "runif", "rweibull", "sd", "setNames", "supsmu",
    "tsp", "tsp<-", "var", "weighted.mean", "xtabs",
];

pub const UTILS: &[&str] = &[
    "capture.output", "data", "find", "getS3method", "head",
    "methods", "read.fwf", "tail", "write.csv2", "write.table",
];

pub const GRAPHICS: &[&str] = &[
    "abline", "arrows", "axis", "barplot", "box",
    "boxplot", "curve", "dotchart", "grconvertX", "grconvertY",
    "grid", "hist", "layout", "lines", "matplot",
    "mtext", "par", "pie", "plot.new", "plot.window",
    "points", "polygon", "rect", "rug", "segments",
    "stem", "stripchart", "text", "title",
];

pub const GRDEVICES: &[&str] = &[
    "adjustcolor", "boxplot.stats", "cm.colors", "col2rgb", "colors",
    "colours", "dev.cur", "dev.off", "gray", "grey",
    "hcl", "heat.colors", "hsv", "palette", "pdf",
    "png", "rainbow", "rgb", "rgb2hsv", "svg",
    "terrain.colors", "topo.colors",
];

pub const METHODS: &[&str] = &[
    "is", "isGeneric", "new", "setClass", "slot",
    "slotNames", "validObject",
];


/// Native-routine backing objects used only by stats fragments. GNU keeps
/// these as registered native symbols rather than R-visible variables, so the
/// oracle inventory cannot attribute them by name; their sole consumers in
/// the rehomed fragment tree establish stats ownership.
pub const STATS_NATIVE_INTERNALS: &[&str] = &[
    ".arima0_eval", ".arima_like", ".fft_c", ".getQ0", ".kalman_fore",
    ".kalman_like", ".kalman_smooth", ".lbfgsb_fit", ".loglin_fit", ".nlm_fit",
    ".r2dtable", ".spline_eval", ".spline_fit", ".stl_fit", "pansari",
];

pub const TOOLS_NATIVE_INTERNALS: &[&str] = &["C_package_dependencies_scan"];

pub const NATIVE_INTERNAL_OWNERS: &[(&str, &[&str])] = &[
    ("stats", STATS_NATIVE_INTERNALS),
    ("tools", TOOLS_NATIVE_INTERNALS),
];

pub const OWNERS: &[(&str, &[&str])] = &[
    ("stats", STATS),
    ("utils", UTILS),
    ("graphics", GRAPHICS),
    ("grDevices", GRDEVICES),
    ("methods", METHODS),
];
