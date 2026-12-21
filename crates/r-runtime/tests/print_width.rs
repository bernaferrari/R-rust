use r_runtime::embed::PureSession;

#[test]
fn quoted_vectors_match_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let text = session
        .eval_output(include_str!("fixtures/quote-options-contract.R"))
        .unwrap();
    assert_eq!(text, include_str!("fixtures/quote-options-contract.out"));
}

#[test]
fn unicode_vector_and_array_columns_match_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let text = session
        .eval_output(include_str!("fixtures/unicode-print-width-contract.R"))
        .unwrap();
    assert_eq!(
        text,
        include_str!("fixtures/unicode-print-width-contract.out")
    );
}

#[test]
fn s3_print_forwards_lazy_arguments_in_their_original_positions() {
    let mut session = PureSession::try_new().expect("initialize session");
    let text = session
        .eval_output(
            r#"{
        n <- 0L
        calls <- 0L
        print.probe <- function(x, first, unused) {
            first
            first
            gc()
            invisible(x)
        }
        result <- print(unused=stop("unexpected force"),
                        x={calls <- calls + 1L; structure(1, class="probe")},
                        first={n <- n + 1L; n})
        c(calls, n, as.integer(result))
    }"#,
        )
        .unwrap();
    assert_eq!(text.trim(), "[1] 1 1 1");
}
