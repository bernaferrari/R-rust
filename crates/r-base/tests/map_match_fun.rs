#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn map_and_mapply_resolve_character_callbacks_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"local({a <- sum; print(Map("a", list(1:5)))})
local({a <- sum; print(mapply("a", list(1:5), SIMPLIFY=FALSE))})
print(Map("sum", list(1:5)))
print(mapply(FUN="sum", list(1:5), SIMPLIFY=FALSE))
local({sum <- 1; print(Map("sum", list(1:5)))})
print(tryCatch(Map("not_a_function", list(1:5)), error=function(e) conditionMessage(e)))
"#,
        )
        .expect("Map/mapply character callback probe");
    assert_eq!(
        output,
        concat!(
            "[[1]]\n[1] 15\n\n",
            "[[1]]\n[1] 15\n\n",
            "[[1]]\n[1] 15\n\n",
            "[[1]]\n[1] 15\n\n",
            "[[1]]\n[1] 15\n\n",
            "[1] \"object 'not_a_function' of mode 'function' was not found\"\n",
        )
    );
}
