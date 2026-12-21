#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn attributed_closures_survive_deparse_and_dput_round_trips() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        f <- structure(function(x,y=2L) x+y, label="add", k=7L)
        text <- deparse(f,control=c("keepInteger","showAttributes"))
        g <- eval(parse(text=text))
        stopifnot(identical(attributes(f),attributes(g)),identical(formals(f),formals(g)),
                  identical(body(f),body(g)),identical(g(3L),5L))
        plain <- deparse(f,control="keepInteger")
        stopifnot(is.null(attributes(eval(parse(text=plain)))))
        h <- structure(function(x) {x+1L},class="tag",flag=TRUE)
        result <- eval(parse(text=capture.output(dput(h))))
        stopifnot(identical(attributes(h),attributes(result)),identical(result(1L),2L))
        no_ref <- structure(function() 1,srcref=3)
        stopifnot(identical(deparse(no_ref,control="showAttributes"),c("function () ","1")))
    "#,
        )
        .unwrap();
}

#[test]
fn a_closure_inside_a_list_prints_its_attributes_once() {
    let output = Session::try_new().expect("initialize session").eval_full(
        r#"
        f <- structure(function() 1, class="xyz")
        print(list(f))
        dput(f)
    "#,
    );
    assert!(output.error.is_none(), "{}", output.output);
    assert_eq!(
        output.stdout,
        concat!(
            "[[1]]\nfunction () \n1\nattr(,\"class\")\n[1] \"xyz\"\n\n",
            "structure(function () \n1, class = \"xyz\")\n",
        )
    );
}
