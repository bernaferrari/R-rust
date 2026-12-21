use r_runtime::embed::PureSession;

macro_rules! contract {
    ($name:ident, $file:literal) => {
        #[test]
        fn $name() {
            let mut session = PureSession::try_new().expect("initialize session");
            session.enable_browser_files();
            let output = session
                .eval_output(include_str!(concat!("fixtures/", $file, ".R")))
                .unwrap();
            assert_eq!(output, include_str!(concat!("fixtures/", $file, ".out")));
        }
    };
}

contract!(
    error_handlers_preserve_condition_and_call,
    "calling-error-handler-public-contract"
);
contract!(
    warning_handlers_muffle_by_class,
    "calling-warning-handler-public-contract"
);
contract!(
    handler_order_visibility_and_gc,
    "condition-handler-stack-public-contract"
);
contract!(
    console_and_text_connections,
    "utils-console-public-contract"
);
contract!(tempfiles_recycle_each_component, "tempfile-public-contract");
