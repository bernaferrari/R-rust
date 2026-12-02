#![forbid(unsafe_code)]
//! Test-only exporter binding the static registration inventory to the
//! evidence producer's resolver schema. It inventories descriptors only and
//! never invokes a registered routine.

use std::env;
use std::fs;

use crate::native_inventory::baked_native_inventory;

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
    let registrations: Vec<_> = baked_native_inventory().collect();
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
        let registration = registrations.iter().copied().find(|registration| {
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
