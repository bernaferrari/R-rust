#![forbid(unsafe_code)]
//! Test-only exporter binding authenticated session registrations to the
//! evidence producer's resolver schema. It inventories descriptors only and
//! never invokes a registered routine.

use std::env;
use std::fs;

use crate::packages::lookup::authenticated_inventory;
use crate::session::Session;

// Only trusted, bundled namespaces. Never interpolate a DLL name from
// the census into R code or try to open an external package.
fn inventory_session() -> Session {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(r#"loadNamespace("grid"); library(splines)"#)
        .expect("bundled namespace installation failed");
    session
}

#[test]
fn resolver_inventory_includes_live_base_registrations_outside_init_tables() {
    let session = inventory_session();
    let registrations = authenticated_inventory(&session.heap);
    for (package, interface, symbol, arity) in [
        ("base", "Fortran", "dtrco", 6),
        ("stats", "Call", "pacf1", 2),
        ("splines", "Call", "spline_value", 5),
    ] {
        let mut matches = registrations
            .iter()
            .filter(|reg| (reg.package, reg.interface, reg.symbol) == (package, interface, symbol));
        assert_eq!(matches.next().map(|reg| reg.arity), Some(arity));
        assert!(matches.next().is_none());
    }
}

#[test]
#[ignore = "evidence exporter run only by scripts/generate_rust_native_inventory.py"]
fn export_native_registration_inventory() {
    let input =
        env::var("RPORT_NATIVE_CENSUS_INPUT").expect("RPORT_NATIVE_CENSUS_INPUT is required");
    let output =
        env::var("RPORT_NATIVE_RESOLVER_OUTPUT").expect("RPORT_NATIVE_RESOLVER_OUTPUT is required");
    let text = fs::read_to_string(input).expect("census input must be readable");
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some("dll\tinterface\tname\tnum_parameters"),
        "unexpected census input header"
    );
    let session = inventory_session();
    let registrations = authenticated_inventory(&session.heap);
    let mut rows = String::from(
        "dll\tinterface\tname\tnum_parameters\tresolver_status\tactual_interface\tactual_arity_kind\tactual_num_parameters\n",
    );
    let mut count = 0usize;
    for line in lines {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 4, "malformed census input row");
        let [dll, interface, name, _arity] = fields.as_slice() else {
            unreachable!()
        };
        let wanted_interface = interface.strip_prefix('.').unwrap_or(interface);
        let registration = registrations.iter().find(|registration| {
            registration.package == *dll
                && registration.interface == wanted_interface
                && registration.symbol == *name
        });
        rows.push_str(line);
        if let Some(registration) = registration {
            let kind = if registration.arity == -1 {
                "variadic"
            } else {
                "fixed"
            };
            rows.push_str(&format!(
                "\tresolved\t.{}\t{kind}\t{}\n",
                registration.interface, registration.arity
            ));
        } else {
            rows.push_str("\tunsupported\t\t\t\n");
        }
        count += 1;
    }
    fs::write(output, rows).expect("resolver output must be writable");
    println!("Exported {count} native registration descriptors without invocation");
}
