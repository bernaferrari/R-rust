fn main() {
    println!("cargo:rerun-if-changed=src/kernsmooth_linbin.c");
    cc::Build::new()
        .file("src/kernsmooth_linbin.c")
        .flag_if_supported("-ffp-contract=off")
        .compile("rport_kernsmooth_linbin");
}
