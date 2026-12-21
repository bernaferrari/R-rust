#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn get_element_uses_exact_names_and_slots_and_replace_leaves_input_intact() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
A <- setClass("A", slots=c(z="character"))
stopifnot(identical(getElement(A(z="yes"), "z"), "yes"),
          is.null(getElement(list(abc=4L),"a")),
          identical(getElement(list(abc=4L),"abc"),4L))
v <- setNames(1:3, letters[1:3])
stopifnot(identical(replace(v,"b",8L), c(a=1L,b=8L,c=3L)),
          identical(v, c(a=1L,b=2L,c=3L)),
          identical(replace(1:4,c(TRUE,FALSE),-1L), c(-1L,2L,-1L,4L)))
"#,
        )
        .unwrap();
}
