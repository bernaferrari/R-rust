use r_runtime::embed::PureSession;

// Explicit bytes keep these probes independent of the host's NaN propagation.
const INPUT: &str = r#"
q <- readBin(as.raw(c(127,248,0,0,0,0,7,162)), "double", endian="big")
s <- readBin(as.raw(c(255,248,0,0,0,0,7,162)), "double", endian="big")
x <- c(q, s, NA_real_, NaN, 1)
"#;

#[test]
fn quiet_and_signed_na_survive_math_and_serialization() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"
cat(is.nan(sin(x)), "\n")
cat(is.nan(gamma(x)), "\n")
cat(is.nan(atan2(x, 1)), "\n")
cat(is.nan(dnorm(x)), "\n")
cat(is.nan(dnorm(NaN, mean=x)), "\n")
cat(is.nan(unserialize(serialize(x, NULL, ascii=TRUE))), "\n")
cat(is.nan(unserialize(serialize(x, NULL, ascii=NA))), "\n")
cat(deparse(complex(real=x, imaginary=x)), "\n")
"#;
    let output = session.eval_output(&format!("{INPUT}{script}")).unwrap();
    let mask = "FALSE FALSE FALSE TRUE FALSE \n";
    assert_eq!(
        output,
        format!(
            "{}FALSE FALSE FALSE TRUE TRUE \n{}c(NA, NA, NA, complex(real=NaN, imaginary=NaN), 1+1i) \n",
            mask.repeat(4),
            mask.repeat(2)
        )
    );
}

#[test]
fn coercion_and_ordering_keep_missing_values_distinct_from_nan_text() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"
cat(is.na(c(x, "text")), "\n")
cat(is.na(rbind(x, "text")[1, ]), "\n")
cat(nzchar(x, keepNA=TRUE), "\n")
cat(is.unsorted(c(1, q)), is.unsorted(c(1, NaN)), is.unsorted(c(2, NaN, 1), na.rm=TRUE), "\n")
cat(levels(factor(x, exclude=q)), "\n")
cat(is.na(levels(factor(c(1,q), levels=c(1,q), exclude=NULL))), "\n")
"#;
    assert_eq!(
        session.eval_output(&format!("{INPUT}{script}")).unwrap(),
        "TRUE TRUE TRUE FALSE FALSE FALSE \n\
         TRUE TRUE TRUE FALSE FALSE \n\
         NA NA NA TRUE TRUE \n\
         NA NA TRUE \n\
         1 NaN \n\
         FALSE TRUE \n"
    );
}
