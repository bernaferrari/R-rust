This is a Blood package (`package.blood` + `.blood` files).
Run `blood guide` for syntax/laws, `blood guide std` for typed stdlib signatures, and `blood guide list` for all topics.
Focus on the port during implementation. Defer validation until the port
is ready for it or the user requests it. Skip Cargo and Rust checks.
During validation, run `blood check`, `blood lint`, `blood build` and
`blood test` in this directory and compare behavior with the shared R fixtures.
