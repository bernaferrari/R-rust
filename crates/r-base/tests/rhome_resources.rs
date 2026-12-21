#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn rhome_components_env_overrides_and_resident_resources_match_gnu_shape() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"for (nm in c('home','bin','share','doc','include','modules','etc','missing')) cat(nm, R.home(nm), '\n')
Sys.setenv(R_SHARE_DIR='/tmp/sharex', R_DOC_DIR='/tmp/docx', R_INCLUDE_DIR='/tmp/incx')
for (nm in c('share','doc','include')) cat('env', nm, R.home(nm), '\n')
Sys.unsetenv(c('R_SHARE_DIR','R_DOC_DIR','R_INCLUDE_DIR'))
z <- paste(readLines(file.path(R.home('doc'), 'COPYING')), collapse='\n')
cat('copying', nchar(z), '\n')
p <- file.path(R.home('share'),'texmf')
cat('lfri', paste(list.files(p, recursive=TRUE, include.dirs=TRUE), collapse=','), '\n')
cat('lfnd', paste(setdiff(list.files(p, all.files=TRUE, no..=TRUE), c('.svn','.DS_Store')), collapse=','), '\n')
"#,
        )
        .expect("R.home resource probe");
    assert_eq!(
        output,
        concat!(
            "home /rport/R \n",
            "bin /rport/R/bin \n",
            "share /rport/R/share \n",
            "doc /rport/R/doc \n",
            "include /rport/R/include \n",
            "modules /rport/R/modules \n",
            "etc /rport/R/etc \n",
            "missing /rport/R/missing \n",
            "env share /tmp/sharex \n",
            "env doc /tmp/docx \n",
            "env include /tmp/incx \n",
            "copying 18010 \n",
            "lfri bibtex,bibtex/bib,bibtex/bib/Rd.bib,bibtex/bst,bibtex/bst/Rd.bst,tex,tex/latex,tex/latex/Rd.sty \n",
            "lfnd bibtex,tex \n",
        )
    );
}
