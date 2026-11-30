// Error handling from R's nmath.h
// ML_WARNING, ML_WARN_return_NAN macros translated to Rust

use core::fmt::Write;
#[cfg(test)]
use std::cell::RefCell;

use crate::constants::*;
use crate::diagnostics::Text;

/// Test-only capture hook retained while legacy warning tests migrate to
/// the explicit sink API. Production builds have no hook or ambient state.
#[cfg(test)]
pub type WarningHook = fn(message: &str);

#[cfg(test)]
thread_local! {
    static WARNING_HOOK: RefCell<Option<WarningHook>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub fn set_warning_hook(hook: Option<WarningHook>) {
    WARNING_HOOK.with(|slot| *slot.borrow_mut() = hook);
}

#[cfg(test)]
fn write_fallback(message: &str) {
    let hook = WARNING_HOOK.with(|slot| *slot.borrow());
    match hook {
        Some(hook) => hook(message),
        None => eprint!("{message}"),
    }
}

#[cfg(not(test))]
fn write_fallback(message: &str) {
    eprint!("{message}");
}

/// Explicit collector for mathlib warnings.
///
/// Mirrors nmath.h's integrated `MATHLIB_WARNING` regime without ambient
/// state: numerical routines append their diagnostics here and the host
/// drains the collection at the primitive boundary, re-signalling every
/// message through R's condition machinery. Keeping the sink as plain
/// caller-owned data preserves GNU's deferred-warning order while avoiding
/// a thread-local queue shared between sessions.
#[derive(Debug, Default)]
pub struct WarningSink {
    messages: Vec<String>,
}

impl WarningSink {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, message: &str) {
        self.messages.push(message.to_owned());
    }

    /// Drain every queued warning in emission order, leaving the sink empty.
    pub fn drain(&mut self) -> Vec<String> {
        std::mem::take(&mut self.messages)
    }

    /// Write the queued warnings to stderr in emission order.
    ///
    /// Compatibility entry points without a sink use this as standalone
    /// libRmath does when its `MATHLIB_WARNING` macro maps to `printf`.
    pub fn drain_to_stderr(&mut self) {
        for message in self.drain() {
            write_fallback(&message);
        }
    }
}

fn emit_warning(message: &str, warnings: &mut WarningSink) {
    warnings.push(message);
}

/// Run a numerical routine against a temporary sink, then apply standalone
/// libRmath's stderr fallback to the collected messages.
pub(crate) fn with_stderr_warnings<T>(f: impl FnOnce(&mut WarningSink) -> T) -> T {
    let mut warnings = WarningSink::new();
    let value = f(&mut warnings);
    warnings.drain_to_stderr();
    value
}

/// Legacy zero-argument drain retained while the primitive dispatcher moves
/// to the explicit sink embedded in `MathState`.
///
/// There is deliberately no hidden queue behind this shim, so it always
/// answers empty. Runtime integration must drain the caller-owned sink
/// instead; removing this adapter is part of the remaining crate-boundary
/// migration.
pub fn drain_warnings() -> Vec<String> {
    Vec::new()
}

/// A plain runtime warning riding the same deferred channel exactly as
/// the mathlib lattice — primitive-level warnings (RNG kind notices and
/// friends) collect here so the drain re-signals them through R's
/// condition machinery with the primitive call attribution.
///
/// This compatibility form follows standalone libRmath and writes to
/// stderr. New host integration uses [`warn_message_to`].
pub fn warn_message(message: &str) {
    write_fallback(message);
}

/// Explicit-sink form of [`warn_message`].
pub fn warn_message_to(message: &str, warnings: &mut WarningSink) {
    emit_warning(message, warnings);
}

/// `MATHLIB_WARNING(_("non-integer %s = %f"), which, value)` — dpq.h's
/// `R_D_nonint_check` warns `x`; pbinom.c warns `n`.
///
/// This compatibility form follows standalone libRmath and writes to
/// stderr. New host integration uses [`ml_warn_nonint_to`].
pub fn ml_warn_nonint(which: &str, value: f64) {
    let mut warnings = WarningSink::new();
    ml_warn_nonint_to(which, value, &mut warnings);
    warnings.drain_to_stderr();
}

/// Explicit-sink form of [`ml_warn_nonint`].
pub fn ml_warn_nonint_to(which: &str, value: f64, warnings: &mut WarningSink) {
    let mut message = Text::<512>::new();
    if write!(&mut message, "non-integer {which} = {value:.6}").is_ok() {
        emit_warning(message.text(), warnings);
    } else {
        // The public API accepts an arbitrary caller-supplied name.
        emit_warning(&format!("non-integer {which} = {value:.6}"), warnings);
    }
}

/// The wrapper-level NaN aggregate exactly as the dpq/bessel wrappers
/// arrange: produced NaNs from non-NaN input emit once after the
/// per-element mathlib warnings queue.
///
/// This compatibility form follows standalone libRmath and writes to
/// stderr. New host integration uses [`warn_nans_produced_to`].
pub fn warn_nans_produced() {
    write_fallback("NaNs produced");
}

/// Explicit-sink form of [`warn_nans_produced`].
pub fn warn_nans_produced_to(warnings: &mut WarningSink) {
    emit_warning("NaNs produced", warnings);
}

/// A mathlib warning whose text is the whole message, not a code template.
///
/// This compatibility form follows standalone libRmath and writes to
/// stderr. New host integration uses [`ml_warn_message_to`].
pub fn ml_warn_message(message: &str) {
    write_fallback(message);
}

/// Explicit-sink form of [`ml_warn_message`].
pub fn ml_warn_message_to(message: &str, warnings: &mut WarningSink) {
    emit_warning(message, warnings);
}

/// Print a mathlib warning.
///
/// Translates nmath.h's `ML_WARNING`: `ME_DOMAIN` is deliberately silent
/// upstream — "We don't report ME_DOMAIN errors as the callers collect
/// ML_NANs into a single warning."
///
/// This compatibility form follows standalone libRmath and writes to
/// stderr. New host integration uses [`ml_warning_to`].
#[inline]
pub fn ml_warning(err_code: u32, func_name: &str) {
    let mut warnings = WarningSink::new();
    ml_warning_to(err_code, func_name, &mut warnings);
    warnings.drain_to_stderr();
}

/// Explicit-sink form of [`ml_warning`].
#[inline]
pub fn ml_warning_to(err_code: u32, func_name: &str, warnings: &mut WarningSink) {
    if err_code <= ME_DOMAIN {
        return;
    }
    let prefix = match err_code {
        ME_RANGE => "value out of range in '",
        ME_NOCONV => "convergence failed in '",
        ME_PRECISION => "full precision may not have been achieved in '",
        ME_UNDERFLOW => "underflow occurred in '",
        _ => "unknown error in '",
    };
    let mut message = Text::<256>::new();
    if writeln!(&mut message, "{prefix}{func_name}'").is_ok() {
        emit_warning(message.text(), warnings);
    } else {
        // Preserve unbounded public names rather than truncating diagnostics.
        emit_warning(&format!("{prefix}{func_name}'\n"), warnings);
    }
}

/// Return NaN after issuing a domain warning.
/// This is a macro in C: { ML_WARNING(ME_DOMAIN, ""); return ML_NAN; }
/// `ME_DOMAIN` is silent (see [`ml_warning`]), matching stock.
#[inline]
pub fn ml_warn_return_nan() -> f64 {
    ML_NAN
}

#[cfg(test)]
mod warning_tests {
    use super::*;

    #[test]
    fn warning_templates_keep_text_for_utf8_and_long_names() {
        let mut warnings = WarningSink::new();
        ml_warning_to(ME_DOMAIN, "silent", &mut warnings);
        for (code, expected) in [
            (ME_RANGE, "value out of range in 'Rλ%s'\n"),
            (ME_NOCONV, "convergence failed in 'Rλ%s'\n"),
            (
                ME_PRECISION,
                "full precision may not have been achieved in 'Rλ%s'\n",
            ),
            (ME_UNDERFLOW, "underflow occurred in 'Rλ%s'\n"),
            (u32::MAX, "unknown error in 'Rλ%s'\n"),
        ] {
            ml_warning_to(code, "Rλ%s", &mut warnings);
            assert_eq!(warnings.drain(), [expected]);
        }
        let name = "λ".repeat(300);
        ml_warning_to(ME_RANGE, &name, &mut warnings);
        ml_warn_nonint_to(&name, -0.25, &mut warnings);
        ml_warn_nonint_to("x", f64::MAX, &mut warnings);
        assert_eq!(
            warnings.drain(),
            [
                format!("value out of range in '{name}'\n"),
                format!("non-integer {name} = -0.250000"),
                format!("non-integer x = {:.6}", f64::MAX),
            ]
        );
    }

    #[test]
    fn sink_collects_warnings_in_order_and_drains_atomically() {
        let mut warnings = WarningSink::new();
        warn_message_to("first", &mut warnings);
        warn_nans_produced_to(&mut warnings);
        ml_warn_message_to("third", &mut warnings);
        assert_eq!(warnings.drain(), ["first", "NaNs produced", "third"]);
        assert!(warnings.drain().is_empty());
    }
}
