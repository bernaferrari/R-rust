#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn maintainer_reads_built_in_package_description() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script("cat(maintainer('stats'), '\\n', sep=''); cat(suppressWarnings(maintainer('impossible_package_name')), '\\n', sep='')")
        .expect("maintainer probe");
    assert_eq!(
        output,
        "R Core Team <do-use-Contact-address@r-project.org>\nNA\n"
    );
}

#[test]
fn str_numeric_scalars_use_gnus_three_digit_format() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "g <- function(x) exp(5*sign(x)*abs(x)^2.1)\nstr(uniroot(function(x) log(g(x)), c(-90,100)))",
        )
        .expect("str uniroot probe");
    assert!(
        output.contains(" $ root      : num 2.59e-05\n")
            && output.contains(" $ f.root    : num 1.17e-09\n")
            && output.contains(" $ estim.prec: num 6.1e-05\n"),
        "unexpected str lattice: {output:?}"
    );
}

#[test]
fn as_data_frame_vector_honors_nm() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "as.data.frame(1:2, nm = 'OneToTwo')\nas.data.frame(LETTERS[1:2], nm = 'FirstLetters')",
        )
        .expect("as.data.frame nm probe");
    assert_eq!(
        output,
        "  OneToTwo\n1        1\n2        2\n  FirstLetters\n1            A\n2            B\n"
    );
}

#[test]
fn proc_time_reports_real_process_and_elapsed_time() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "pt0 <- proc.time()\nfor (i in 1:2000) sqrt(i)\npt1 <- proc.time()\ncat(paste(names(pt0), collapse=','), '|', paste(class(pt0), collapse=','), '|', length(pt0), '\\n', sep='')\ncat(paste(pt0[1] + pt0[2] > 0, pt1[3] >= pt0[3], pt1[1] >= pt0[1], pt1[2] >= pt0[2], pt1[4] >= pt0[4], pt1[5] >= pt0[5]), '\\n', sep='')",
        )
        .expect("proc_time structure/monotonicity probe");
    assert_eq!(
        output,
        "user.self,sys.self,elapsed,user.child,sys.child|proc_time|5\nTRUE TRUE TRUE TRUE TRUE TRUE\n"
    );
}

#[test]
fn serialize_to_connection_returns_visible_null() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "cat('start\\n', sep='')\nserialize(1:3, con <- file(tempfile(), 'wb')); close(con)\ncat('end\\n', sep='')",
        )
        .expect("serialize visibility probe");
    assert_eq!(output, "start\nNULL\nend\n");
}

#[test]
fn deparse_escapes_backslashes_and_backticks_in_invalid_names() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "f <- function(x) switch(x,\"\\\\dbc\"=2,3)\ncat(paste(deparse(f), collapse='|'), '\\n', sep='')\ncat(paste(deparse(parse(text=deparse(f))[[1]]), collapse='|'), '\\n', sep='')\ncat(deparse(as.name(\"`\"), backtick=TRUE), '\\n', sep='')\ncat(deparse(as.name(\"\\\\\"), backtick=TRUE), '\\n', sep='')\ncat(deparse(as.name(\"a`b\\\\c\"), backtick=TRUE), '\\n', sep='')",
        )
        .expect("deparse escaping probe");
    assert_eq!(
        output,
        "function (x) |switch(x, `\\\\dbc` = 2, 3)\nfunction(x) switch(x, `\\\\dbc` = 2, 3)\n`\\``\n`\\\\`\n`a\\`b\\\\c`\n"
    );
}

#[test]
fn aov_fit_call_stays_the_originating_aov_call() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "br <- warpbreaks\nfit <- aov(breaks ~ wool + tension, data = br, na.action = na.exclude)\ncat(deparse(fit$call), '\\n')",
        )
        .expect("aov call probe");
    assert_eq!(
        output,
        "aov(formula = breaks ~ wool + tension, data = br, na.action = na.exclude) \n"
    );
}

#[test]
fn is_na_dispatch_probe_evaluates_random_argument_once() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "set.seed(1)\ninvisible(is.na(rbeta(5000, 100, 0.001)))\ncat(paste(.Random.seed[1:3], collapse=','), '\\n')",
        )
        .expect("is.na random-stream probe");
    assert_eq!(output, "110403,74,1864130915 \n");
}

#[test]
fn external_pointers_print_pointer_shells() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script("y <- file(''); z <- attr(y, 'conn_id'); close(y); print(z)")
        .expect("external pointer print probe");
    assert!(
        output.starts_with("<pointer: 0x") && output.ends_with(">\n"),
        "unexpected external pointer rendering: {output:?}"
    );
}

#[test]
fn replacement_uses_symbol_print_names_except_on_environments() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- c(a=2, b=3)
        x[[quote(b)]] <- pi
        x[[quote(new)]] <- 7
        stopifnot(identical(x, c(a=2, b=pi, new=7)))
        y <- list(foo=1, bar=2)
        y[[quote(foo)]] <- NULL
        stopifnot(identical(y, list(bar=2)))
        y[[quote(bar)]] <- NULL
        stopifnot(identical(names(y), character()))
        e <- new.env()
        msg <- tryCatch({e[[quote(x)]] <- 3}, error=conditionMessage)
        stopifnot(identical(msg, "wrong args for environment subassignment"))
    "#,
        )
        .unwrap();
}

#[test]
fn non_syntactic_attribute_tags_round_trip_as_data() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        for (n in c("Object created", "next", "a`b", "a\\b", "a\"b")) {
            x <- 4
            attr(x, n) <- "today"
            stopifnot(identical(eval(parse(text=deparse(x))), x))
        }
    "#,
        )
        .unwrap();
}

#[test]
fn logic_and_comparisons_keep_the_first_matching_labels() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- c(a=TRUE,b=FALSE)
        y <- c(d=TRUE,e=FALSE)
        z <- unname(x)
        m <- matrix(x, dimnames=list(names(x), NULL))
        for (f in list(`&`, `|`, `==`, `!=`)) {
            stopifnot(identical(names(f(z,x)),names(x)),
                      identical(names(f(y,x)),names(y)),
                      is.null(names(f(z,x[1]))),
                      identical(names(f(logical(),setNames(logical(),character()))),character()),
                      identical(dimnames(f(matrix(z),m)),dimnames(m)))
        }
    "#,
        )
        .unwrap();
}

#[test]
fn empty_subassignment_avoids_growth_but_preserves_atomic_promotion() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- numeric()
        x[1] <- numeric()
        x["unused"] <- numeric()
        stopifnot(identical(x, numeric()))
        x[1:2] <- list()
        stopifnot(identical(x, numeric()))
        x[integer()] <- character()
        stopifnot(identical(x, character()))
        y <- NULL
        y[1] <- NULL
        y[3] <- integer()
        y[,2] <- character()
        y[3,4,5] <- list()
        stopifnot(is.null(y))
        y[character()] <- "A"
        stopifnot(identical(y,character()))
        m <- m0 <- matrix(,0,4)
        m[,1:2] <- list()
        a <- a0 <- array("",0:2)
        a[,1,] <- expression()
        stopifnot(identical(m,m0),identical(a,a0))
        for (lhs in list(1:2, list(1))) {
            for (rhs in list(numeric(), list(), expression())) {
                x <- lhs
                stopifnot(identical(tryCatch({x[1] <- rhs}, error=conditionMessage),
                                    "replacement has length zero"))
            }
        }
    "#,
        )
        .unwrap();
}

#[test]
fn symmetry_accepts_zero_square_matrices_before_eigen_rejects_them() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        for (m in list(matrix(1,0,0),matrix(1+0i,0,0))) {
            stopifnot(isSymmetric(m), identical(tryCatch(eigen(m), error=conditionMessage),
                                               "0 x 0 matrix"))
        }
        stopifnot(!isSymmetric(matrix(1,0,2)), !isSymmetric(matrix(1,2,0)))
    "#,
        )
        .unwrap();
}

#[test]
fn connection_pointer_serials_follow_creation_across_close_and_slot_reuse() {
    let run = || {
        Session::try_new()
            .expect("initialize session")
            .eval_script(
                r#"
        con <- rawConnection(raw(), "wb")
        slot <- as.integer(con)
        first <- attr(con,"conn_id")
        alias <- attr(getConnection(slot),"conn_id")
        close(con)
        invisible(gc())
        nextCon <- file("")
        second <- attr(nextCon,"conn_id")
        stopifnot(identical(as.integer(nextCon),slot))
        close(nextCon)
        thirdCon <- textConnection("saved","w")
        third <- attr(thirdCon,"conn_id")
        close(thirdCon)
        stopifnot(identical(first,alias), !identical(first,second), !identical(second,third))
        print(first)
        print(alias)
        print(second)
        print(third)
        print(new("externalptr"))
    "#,
            )
            .expect("connection identity probe")
    };
    let output = run();
    assert_eq!(output, run(), "fresh sessions have separate counters");
    let ids: Vec<_> = output
        .lines()
        .map(|line| {
            let digits = line
                .strip_prefix("<pointer: 0x")
                .and_then(|s| s.strip_suffix('>'))
                .unwrap();
            u64::from_str_radix(digits, 16).unwrap()
        })
        .collect();
    // The first ID depends on how many connections startup already created.
    let first = ids[0];
    assert_ne!(first, 0);
    assert_eq!(ids, [first, first, first + 1, first + 2, 0]);
}
