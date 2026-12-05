#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn maintainer_reads_built_in_package_description() {
    let mut session = Session::new();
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
    let mut session = Session::new();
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
    let mut session = Session::new();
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
fn proc_time_prints_gnus_three_column_summary() {
    let mut session = Session::new();
    let output = session
        .eval_script("proc.time()")
        .expect("proc_time print probe");
    assert_eq!(
        output,
        "   user  system elapsed \n      0       0       0 \n"
    );
}

#[test]
fn aov_fit_call_stays_the_originating_aov_call() {
    let mut session = Session::new();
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
    let mut session = Session::new();
    let output = session
        .eval_script(
            "set.seed(1)\ninvisible(is.na(rbeta(5000, 100, 0.001)))\ncat(paste(.Random.seed[1:3], collapse=','), '\\n')",
        )
        .expect("is.na random-stream probe");
    assert_eq!(output, "110403,74,1864130915 \n");
}

#[test]
fn external_pointers_print_pointer_shells() {
    let mut session = Session::new();
    let output = session
        .eval_script("y <- file(''); z <- attr(y, 'conn_id'); close(y); print(z)")
        .expect("external pointer print probe");
    assert!(
        output.starts_with("<pointer: 0x") && output.ends_with(">\n"),
        "unexpected external pointer rendering: {output:?}"
    );
}
