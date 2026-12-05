#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn cstack_info_reports_recursive_usage_ordering() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"f <- function(depth) if(depth < 20) f(depth+1) else Cstack_info()
z <- f(0)
z10 <- f(10)
cat(paste(names(z), collapse='|'), '\n')
cat(z[2] > z10[2], z[4] > z10[4], z[3] == 1, z[1] >= z[2], '\n')
"#,
        )
        .expect("Cstack_info recursion probe");
    assert_eq!(
        output,
        "size|current|direction|eval_depth \nTRUE TRUE TRUE TRUE \n"
    );
}
