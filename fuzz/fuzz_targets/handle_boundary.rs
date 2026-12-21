#![no_main]

use libfuzzer_sys::fuzz_target;
use r_runtime::embed::PureSession;

thread_local! {
    // See eval_boundary.rs: one thread-local session per process.
    static SESSION: std::cell::RefCell<Option<PureSession>> =
        const { std::cell::RefCell::new(None) };
}

fuzz_target!(|data: &[u8]| {
    if data.is_empty() {
        return;
    }
    SESSION.with(|cell| {
        {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                *slot = Some(PureSession::try_new().expect("session init must not fail"));
            }
        }
        let mut slot = cell.borrow_mut();
        let Some(session) = slot.as_mut() else { return };
        let payload = String::from_utf8_lossy(data).into_owned();
        if let Ok(handle) = session.define_handle(&payload) {
            let _ = session.read_handle(&handle);
            let half = &data[..data.len() / 2];
            let _ = session.set_handle(&handle, &String::from_utf8_lossy(half));
            let _ = session.update_handle(&handle, "NULL");
            let _ = session.remove_handle(&handle);
            // Stale use must error, never panic.
            let _ = session.read_handle(&handle);
        }
        let _ = session.eval("gc()");
    });
});
