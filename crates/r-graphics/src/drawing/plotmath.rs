//! Convert quoted plot labels without evaluating language objects. The
//! portable engine owns script placement, font sizing and rotation.
use super::*;
use r_graphics_engine::math::MathExpr;

pub(super) fn label(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<MathExpr, EvalError> {
    let mut remaining = 4096;
    expression(heap, interner, value, 0, &mut remaining)
}

fn expression(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: usize,
    remaining: &mut usize,
) -> Result<MathExpr, EvalError> {
    use MathExpr::{Row, Text, Variable};
    if depth >= 48 || *remaining == 0 {
        return Err(EvalError::TypeError("plotmath expression too complex"));
    }
    *remaining -= 1;
    let mut child = |v| expression(heap, interner, v, depth + 1, remaining);
    match heap.object(value) {
        Some(RObject::Symbol { name, .. }) => {
            let name = interner.symbol_name(*name);
            let greek = match name {
                "alpha" => "α",
                "beta" => "β",
                "gamma" => "γ",
                "delta" => "δ",
                "epsilon" => "ε",
                "zeta" => "ζ",
                "eta" => "η",
                "theta" => "θ",
                "iota" => "ι",
                "kappa" => "κ",
                "lambda" => "λ",
                "mu" => "μ",
                "nu" => "ν",
                "xi" => "ξ",
                "omicron" => "ο",
                "pi" => "π",
                "rho" => "ρ",
                "sigma" => "σ",
                "tau" => "τ",
                "upsilon" => "υ",
                "phi" => "φ",
                "chi" => "χ",
                "psi" => "ψ",
                "omega" => "ω",
                "Gamma" => "Γ",
                "Delta" => "Δ",
                "Theta" => "Θ",
                "Lambda" => "Λ",
                "Xi" => "Ξ",
                "Pi" => "Π",
                "Sigma" => "Σ",
                "Upsilon" => "Υ",
                "Phi" => "Φ",
                "Psi" => "Ψ",
                "Omega" => "Ω",
                "infinity" => "∞",
                "degree" => "°",
                "partialdiff" => "∂",
                _ => return Ok(Variable(name.to_owned())),
            };
            Ok(Text(greek.to_owned()))
        }
        Some(RObject::String(values)) => Ok(Text(
            values
                .first()
                .map(|v| interner.string_text(*v).to_owned())
                .unwrap_or_default(),
        )),
        Some(RObject::Language { car, cdr, .. }) => {
            let name = match heap.object(*car) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name),
                _ => return Ok(Text(r_core::print::deparse(heap, interner, value))),
            };
            let args = r_core::prim::raw_args(heap, *cdr);
            Ok(match (name, args.as_slice()) {
                ("[", [base, index]) => MathExpr::Scripts {
                    base: Box::new(child(*base)?),
                    sub: Some(Box::new(child(*index)?)),
                    sup: None,
                },
                ("^", [base, power]) => MathExpr::Scripts {
                    base: Box::new(child(*base)?),
                    sup: Some(Box::new(child(*power)?)),
                    sub: None,
                },
                ("frac" | "over", [a, b]) => {
                    MathExpr::Fraction(Box::new(child(*a)?), Box::new(child(*b)?))
                }
                ("sqrt", [arg]) => MathExpr::Radical(Box::new(child(*arg)?)),
                ("{", [arg]) => child(*arg)?,
                ("(", [arg]) => Row(vec![Text("(".into()), child(*arg)?, Text(")".into())]),
                ("+" | "-", [arg]) => Row(vec![Text(name.into()), child(*arg)?]),
                (
                    "*" | "~" | "+" | "-" | "/" | "==" | "!=" | "%*%" | "<" | ">" | "<=" | ">=",
                    [a, b],
                ) => {
                    let op = match name {
                        "*" => "",
                        "~" => " ",
                        "==" => " = ",
                        "!=" => " ≠ ",
                        "%*%" => " × ",
                        "<=" => " ≤ ",
                        ">=" => " ≥ ",
                        _ => name,
                    };
                    Row(vec![child(*a)?, Text(op.into()), child(*b)?])
                }
                _ => Text(r_core::print::deparse(heap, interner, value)),
            })
        }
        _ => Ok(Text(r_core::print::deparse_with_width_control(
            heap, interner, value, false, 500, 0,
        ))),
    }
}
