//! R-facing metadata for the GNU compatibility target in oracle/r-oracle.json.

macro_rules! version {
    ($major:literal, $minor:literal, $patch:literal) => {
        pub const COMPONENTS: [i32; 3] = [$major, $minor, $patch];
        pub const PACKED_VERSION: u32 = ($major << 16) | ($minor << 8) | $patch;
        pub const MAJOR: &str = stringify!($major);
        pub const MINOR: &str = concat!(stringify!($minor), ".", stringify!($patch));
        pub const NUMERIC_VERSION: &str = concat!(
            stringify!($major),
            ".",
            stringify!($minor),
            ".",
            stringify!($patch)
        );
        pub const VERSION_STRING: &str = concat!(
            "R version ",
            stringify!($major),
            ".",
            stringify!($minor),
            ".",
            stringify!($patch),
            " (Rust Port; GNU compatibility target)"
        );
    };
}

version!(4, 7, 0);

pub const FIELDS: [(&str, &str); 14] = [
    ("platform", "rust-port"),
    ("arch", std::env::consts::ARCH),
    (
        "os",
        if cfg!(target_os = "macos") {
            "darwin"
        } else {
            std::env::consts::OS
        },
    ),
    ("system", "rust-port"),
    ("status", "Under development (unstable)"),
    ("major", MAJOR),
    ("minor", MINOR),
    ("year", "2026"),
    ("month", "08"),
    ("day", "27"),
    ("svn rev", "90451"),
    ("language", "R"),
    ("version.string", VERSION_STRING),
    ("nickname", "Unsuffered Consequences"),
];
