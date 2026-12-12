# Compare the original source, coercion and ABI fixtures on the exact GNU
# build in CI. Compile the direct R_strtod5 bridge in an isolated directory.
number_oracle <- function(bridge) {
    force(bridge)
    build <- tempfile("number-oracle-")
    stopifnot(dir.create(build))
    old <- setwd(build)
    on.exit({
        setwd(old)
        unlink(build, recursive = TRUE)
    })
    stopifnot(file.copy(bridge, "number_oracle.c"))
    status <- system2(file.path(R.home("bin"), "R"), c("CMD", "SHLIB", "number_oracle.c"))
    stopifnot(status == 0L)
    lib <- dyn.load(paste0("number_oracle", .Platform$dynlib.ext))
    on.exit(dyn.unload(lib[["path"]]), add = TRUE, after = FALSE)
    sym <- getNativeSymbolInfo("number_probe", lib)$address
    digits <- .Machine$longdouble.digits
    if (is.null(digits)) digits <- .Machine$double.digits
    cat("platform", R.version$platform, R.version[["svn rev"]], .Platform$endian,
        .Machine$sizeof.longdouble, digits, "\n")
    stopifnot(.Platform$endian == "little")
    hex <- function(x) paste(sprintf("%02x", as.integer(x)), collapse = "")
    encode <- function(x) hex(writeBin(x, raw(), endian = "little"))
    rounded <- Re(signif(1.678932e-305+0i, 5))
    cat("signif", encode(1.678932e-305), encode(1.6789e-305), encode(rounded), sep = "|")
    cat("\n")
    stopifnot(identical(encode(rounded), "7bc21f444b94a700"))
    inputs <- c("", " ", ".", "+.", "-.", "+1e+", "-1e+", "9007199254740993",
                "+9007199254740993", "-9007199254740993", "0x20000000000001",
                "-0x20000000000001", "NA", "+NA", "-NA", " NaN", "-NaN")
    for(s in inputs) for(allow in 0:1) for(exact in c(0L, 1L, NA_integer_)) {
        msgs <- character()
        value <- withCallingHandlers(.Call(sym, s, allow, exact), warning = function(w) {
            msgs <<- c(msgs, conditionMessage(w))
            invokeRestart("muffleWarning")
        })
        cat("abi", hex(charToRaw(s)), allow, exact, hex(value[[1L]]), value[[2L]],
            value[[3L]], paste(msgs, collapse = ";"), sep = "|")
        cat("\n")
    }
    inputs <- c("", " ", "\t\n", "0", "-0", "+0", "1", "-2.5", ".5", "1.",
                "  +1.25e2 ", "3.141592653589793", "0.99999999999999978",
                "0.99999999999999977", "0.99999999999999979", "1e-308", "5e-324", "1e309",
                "1e999999999999", "0e999999999999", "-0e999999999999", "1e-999999999999",
                "NaN", "nan", "NAN", "-NaN", "+NaN", "Inf", "infinity", "-INF", "+Infinity",
                "NA", "nan(payload)", "NaNx", "Infinityx", "1e", "1e+", "1e-", "1junk", ".", "+", "-",
                "0x1", "0Xf", "0x1p3", "0x1.8", "0x.8", "0x1.8p-1", "0x1p-1074",
                "0x1p1024", "0x0p99999999", "0xg", "0x.", "0x1p", "0x1p+", "0x1.2.3",
                "2147483647", "2147483648", "-2147483648", "3.9", "1\v", "1\f",
                "3i", "1+2i", "1-2i", "1e-2+3e+2i", "1+0x1p-3i", "i", "+i", "1+i")
    for(s in inputs) for(mode in c("double", "integer", "complex")) {
      warnings <- character()
      answer <- withCallingHandlers(switch(mode, double=as.double(s), integer=as.integer(s), complex=as.complex(s)),
           warning=function(w) {warnings <<- c(warnings, conditionMessage(w)); invokeRestart("muffleWarning")})
      cat("number", hex(charToRaw(s)), mode, encode(answer), paste(warnings,collapse=";"), sep="|")
      cat("\n")
    }
    inputs <- c("0.99999999999999978", "0.99999999999999977", "0.99999999999999979",
                "0.99999999999999978i", "0.99999999999999978L", "1.9999999999999998",
                "1.9999999999999998i", "1.9999999999999998L", "1e-308", "1e-320",
                "5e-324", "1e309", "0e99999999999999", "1.e0", ".125", "010",
                "0x1.2", "0x1p-1074", "0x.", "2147483647L", "2147483648L")
    for (s in inputs) {
        value <- suppressWarnings(eval(parse(text=s)))
        cat("lexical", hex(charToRaw(s)), typeof(value), encode(value), sep="|")
        cat("\n")
    }
}
number_oracle(normalizePath("scripts/number_oracle.c", mustWork = TRUE))
