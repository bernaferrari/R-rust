use r_runtime::embed::PureSession;

macro_rules! contract {
    ($test:ident,$fixture:literal) => {
        #[test]
        fn $test() {
            let mut session = PureSession::try_new().expect("initialize session");
            let result = session
                .eval_output(include_str!(concat!("fixtures/", $fixture, ".R")))
                .unwrap();
            assert_eq!(result, include_str!(concat!("fixtures/", $fixture, ".out")));
        }
    };
}

contract!(perl_character_classes, "perl-class-family-contract");
contract!(grep_selection, "grep-owned-index-contract");
contract!(empty_matches, "perl-empty-pattern-contract");
contract!(capture_matrices, "gregexpr-capture-attribution-contract");
contract!(unicode_and_byte_offsets, "regex-unicode-public-contract");
contract!(pcre_alpha_assertions, "pcre-alpha-assertion-contract");
contract!(
    pcre_backtracking_control,
    "pcre-backtracking-control-contract"
);
