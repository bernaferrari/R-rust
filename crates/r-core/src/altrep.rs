#![forbid(unsafe_code)]
//! ALTREP concrete providers and read-only access helpers.
//!
//! The object model stores an ALTREP as a provider trait object. This module
//! owns the first concrete representation — GNU's compact integer sequence —
//! plus the validation and borrowing helpers consumers use when they have only
//! an immutable heap reference and therefore cannot expand the object in place.

use crate::object::{AltrepLogicalType, AltrepProvider, NA_INTEGER, RObject};

/// GNU's compact integer sequence representation: `first, first + increment,
/// ...` for `len` elements with increment exactly `1` or `-1`.
///
/// The endpoint check mirrors GNU's `R_compact_intrange`: `NA_INTEGER` is
/// not a valid sequence element and the final endpoint must remain inside the
/// ordinary integer range. Validating that invariant at construction means
/// element access can never overflow or silently manufacture NA sentinels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactSeq {
    len: usize,
    first: i32,
    increment: i32,
}

impl CompactSeq {
    /// Construct a sequence of `len` elements beginning at `first` and moving
    /// by `increment`. Returns `None` for increments outside GNU's supported
    /// ±1 forms or for a sequence whose endpoint leaves the non-NA integer
    /// range.
    pub fn new(len: usize, first: i32, increment: i32) -> Option<CompactSeq> {
        if !matches!(increment, 1 | -1) || first == NA_INTEGER {
            return None;
        }
        if len > 0 {
            let offset = (len - 1) as i128;
            let last = i128::from(first) + i128::from(increment) * offset;
            if last <= i128::from(NA_INTEGER) || last > i128::from(i32::MAX) {
                return None;
            }
        }
        Some(CompactSeq {
            len,
            first,
            increment,
        })
    }

    /// Construct the integer range `first:last`, choosing GNU's ±1 increment
    /// from the endpoint order. This is the shape `1:n` compacts to; the
    /// length is derived exactly as GNU's inclusive endpoint arithmetic.
    pub fn int_range(first: i32, last: i32) -> Option<CompactSeq> {
        if first == NA_INTEGER || last == NA_INTEGER {
            return None;
        }
        let width = if first <= last {
            i64::from(last) - i64::from(first) + 1
        } else {
            i64::from(first) - i64::from(last) + 1
        };
        let len = usize::try_from(width).ok()?;
        CompactSeq::new(len, first, if first <= last { 1 } else { -1 })
    }

    pub(crate) fn length(&self) -> usize {
        self.len
    }

    /// Use the same one-GiB dense allocation ceiling as real colon
    /// sequences. Never expand a larger provider, including through an
    /// immutable read (which has no access to the session's heap limit).
    pub(crate) fn fits_dense(&self) -> bool {
        self.len <= (1 << 30) / size_of::<i32>()
    }

    pub(crate) fn integer_values(&self) -> Vec<i32> {
        if self.len == 0 {
            return Vec::new();
        }
        let last =
            (i64::from(self.first) + (self.len as i64 - 1) * i64::from(self.increment)) as i32;
        if self.increment == 1 {
            (self.first..=last).collect()
        } else {
            (last..=self.first).rev().collect()
        }
    }

    /// Extrema of a non-empty unit-step sequence in ascending order.
    pub fn bounds(&self) -> Option<(i32, i32)> {
        let last = self.elt_int(self.len.checked_sub(1)?)?;
        Some((self.first.min(last), self.first.max(last)))
    }

    pub fn sum(&self) -> f64 {
        // GNU's compact sequence sum uses the length and endpoint sum.
        let len = self.len as f64;
        (len / 2.0) * (2.0 * f64::from(self.first) + f64::from(self.increment) * (len - 1.0))
    }

    pub fn first(&self) -> i32 {
        self.first
    }

    pub fn increment(&self) -> i32 {
        self.increment
    }
}

impl AltrepProvider for CompactSeq {
    fn compact_integer_sequence(&self) -> Option<&CompactSeq> {
        Some(self)
    }

    fn len(&self) -> usize {
        self.len
    }

    fn logical_type(&self) -> AltrepLogicalType {
        AltrepLogicalType::Integer
    }

    fn materialize(&self) -> Option<RObject> {
        self.fits_dense()
            .then(|| RObject::Integer(self.integer_values()))
    }

    fn elt_int(&self, index: usize) -> Option<i32> {
        if index >= self.len {
            return None;
        }
        let value = i128::from(self.first) + i128::from(self.increment) * (index as i128);
        // Construction validated the monotone endpoint range, so every
        // intermediate value is inside the same non-NA i32 interval.
        Some(value as i32)
    }
}

/// Compact arithmetic sequence over `f64` for large `:` ranges whose endpoints
/// exceed the non-NA `i32` bounds of `CompactSeq` (e.g. `1:(2^31 + 1)`).
#[derive(Clone, Debug, PartialEq)]
pub struct CompactRealSeq {
    len: usize,
    first: f64,
    step: f64,
}

impl CompactRealSeq {
    pub fn new(len: usize, first: f64, step: f64) -> Option<Self> {
        if !first.is_finite() || !matches!(step, 1.0 | -1.0) {
            return None;
        }
        Some(Self { len, first, step })
    }

    pub fn length(&self) -> usize {
        self.len
    }

    pub fn fits_dense(&self) -> bool {
        self.len <= (1usize << 27)
    }
}

impl AltrepProvider for CompactRealSeq {
    fn len(&self) -> usize {
        self.len
    }

    fn logical_type(&self) -> AltrepLogicalType {
        AltrepLogicalType::Real
    }

    fn materialize(&self) -> Option<RObject> {
        if !self.fits_dense() {
            return None;
        }
        let mut out = Vec::new();
        out.try_reserve_exact(self.len).ok()?;
        for i in 0..self.len {
            out.push(self.first + self.step * i as f64);
        }
        Some(RObject::Real(out))
    }

    fn elt_real(&self, index: usize) -> Option<f64> {
        (index < self.len).then_some(self.first + self.step * index as f64)
    }
}

/// Whether `body` is an honest dense representation of `provider`: exactly
/// the declared vector type and exactly the provider's length. Consumers use
/// this even when a provider overrides bulk materialization; accepting a type
/// or length lie would corrupt every downstream read path.
pub fn materialization_is_valid(provider: &dyn AltrepProvider, body: &RObject) -> bool {
    let len = match body {
        RObject::Logical(values) | RObject::Integer(values) => values.len(),
        RObject::Real(values) => values.len(),
        _ => return false,
    };
    if len != provider.len() {
        return false;
    }
    match provider.logical_type() {
        AltrepLogicalType::Logical => matches!(body, RObject::Logical(_)),
        AltrepLogicalType::Integer => matches!(body, RObject::Integer(_)),
        AltrepLogicalType::Real => matches!(body, RObject::Real(_)),
        AltrepLogicalType::Unknown => false,
    }
}

/// Materialize and validate a provider without mutating any heap object.
pub fn validated_materialization(provider: &dyn AltrepProvider) -> Option<RObject> {
    let body = provider.materialize()?;
    materialization_is_valid(provider, &body).then_some(body)
}

/// Borrow a plain object or own the dense read of an ALTREP object.
///
/// Print, serialization, and host snapshot export are immutable consumers:
/// they may not call `Heap::materialize_altrep`, yet still must observe the
/// vector values. This wrapper lets them share the ordinary dense-object code
/// path with no heap mutation and no counterfeit `Altrep` payload leaking
/// through their exhaustive matches.
pub enum ObjectRead<'a> {
    Borrowed(&'a RObject),
    Owned(RObject),
}

impl ObjectRead<'_> {
    pub fn as_object(&self) -> &RObject {
        match self {
            ObjectRead::Borrowed(object) => object,
            ObjectRead::Owned(object) => object,
        }
    }
}

impl std::ops::Deref for ObjectRead<'_> {
    type Target = RObject;

    fn deref(&self) -> &RObject {
        self.as_object()
    }
}

/// Resolve one object for an immutable consumer. Plain objects stay borrowed;
/// ALTREP objects materialize into owned dense vectors through their provider.
/// `None` means the provider cannot honestly produce its declared vector.
pub fn read_object(object: &RObject) -> Option<ObjectRead<'_>> {
    match object {
        RObject::Altrep(provider) => {
            validated_materialization(provider.as_ref()).map(ObjectRead::Owned)
        }
        _ => Some(ObjectRead::Borrowed(object)),
    }
}

/// Owned-copy variant of [`read_object`] for consumers that already clone the
/// object to end a borrow. Plain objects clone exactly as before; ALTREP
/// objects become their validated dense representation instead.
pub fn read_object_copy(object: &RObject) -> Option<RObject> {
    match object {
        RObject::Altrep(provider) => validated_materialization(provider.as_ref()),
        _ => Some(object.clone()),
    }
}

/// Length of the vector-shaped objects, reading ALTREP length directly from
/// the provider rather than requiring expansion.
pub fn vector_len(object: &RObject) -> Option<usize> {
    match object {
        RObject::Logical(values) | RObject::Integer(values) => Some(values.len()),
        RObject::Real(values) => Some(values.len()),
        RObject::Complex(values) => Some(values.len()),
        RObject::String(values) => Some(values.len()),
        RObject::Raw(values) => Some(values.len()),
        RObject::List(values) | RObject::Expression(values) => Some(values.len()),
        RObject::Altrep(provider) => Some(provider.len()),
        _ => None,
    }
}

/// Read one integer/logical element through the uniform dense-or-provider
/// surface. No coercion is performed here; real vectors intentionally answer
/// `None` so callers choose their coercion strategy explicitly.
pub fn int_elt(object: &RObject, index: usize) -> Option<i32> {
    match object {
        RObject::Logical(values) | RObject::Integer(values) => values.get(index).copied(),
        RObject::Altrep(provider)
            if matches!(
                provider.logical_type(),
                AltrepLogicalType::Logical | AltrepLogicalType::Integer
            ) =>
        {
            provider.elt_int(index)
        }
        _ => None,
    }
}

/// Read one real element through the uniform dense-or-provider surface. No
/// numeric widening is performed here.
pub fn real_elt(object: &RObject, index: usize) -> Option<f64> {
    match object {
        RObject::Real(values) => values.get(index).copied(),
        RObject::Altrep(provider) if matches!(provider.logical_type(), AltrepLogicalType::Real) => {
            provider.elt_real(index)
        }
        _ => None,
    }
}

/// Copy an integer/logical vector as i32 elements, reading ALTREP either
/// through its bulk representation or through the provider's own override.
pub fn int_elements(object: &RObject) -> Option<Vec<i32>> {
    match object {
        RObject::Logical(values) | RObject::Integer(values) => Some(values.clone()),
        RObject::Altrep(provider) => match validated_materialization(provider.as_ref())? {
            RObject::Logical(values) | RObject::Integer(values) => Some(values),
            _ => None,
        },
        _ => None,
    }
}

/// Copy a real vector as f64 elements through the same read-only surface.
pub fn real_elements(object: &RObject) -> Option<Vec<f64>> {
    match object {
        RObject::Real(values) => Some(values.clone()),
        RObject::Altrep(provider) => match validated_materialization(provider.as_ref())? {
            RObject::Real(values) => Some(values),
            _ => None,
        },
        _ => None,
    }
}

/// Copy logical/integer/real numeric input as reals with GNU's integer-NA to
/// real-NA bit-pattern widening exactly as the dense coercion path does.
pub fn numeric_elements_as_real(object: &RObject) -> Option<Vec<f64>> {
    match object {
        RObject::Real(values) => Some(values.clone()),
        RObject::Logical(values) | RObject::Integer(values) => Some(
            values
                .iter()
                .map(|value| {
                    if *value == NA_INTEGER {
                        f64::from_bits(crate::object::NA_REAL_BITS)
                    } else {
                        *value as f64
                    }
                })
                .collect(),
        ),
        RObject::Altrep(provider) => match provider.logical_type() {
            AltrepLogicalType::Logical | AltrepLogicalType::Integer => {
                let values = int_elements(object)?;
                Some(
                    values
                        .iter()
                        .map(|value| {
                            if *value == NA_INTEGER {
                                f64::from_bits(crate::object::NA_REAL_BITS)
                            } else {
                                *value as f64
                            }
                        })
                        .collect(),
                )
            }
            AltrepLogicalType::Real => real_elements(object),
            AltrepLogicalType::Unknown => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn compact_seq_reads_ascending_and_descending_elements() {
        let ascending = CompactSeq::int_range(1, 5).expect("valid ascending range");
        assert_eq!(ascending.len(), 5);
        assert_eq!(ascending.first(), 1);
        assert_eq!(ascending.increment(), 1);
        assert_eq!(
            (0..5).map(|i| ascending.elt_int(i)).collect::<Vec<_>>(),
            vec![Some(1), Some(2), Some(3), Some(4), Some(5)]
        );
        assert_eq!(ascending.elt_int(5), None);

        let descending = CompactSeq::int_range(5, 1).expect("valid descending range");
        assert_eq!(descending.len(), 5);
        assert_eq!(descending.increment(), -1);
        assert_eq!(
            (0..5).map(|i| descending.elt_int(i)).collect::<Vec<_>>(),
            vec![Some(5), Some(4), Some(3), Some(2), Some(1)]
        );
    }

    #[test]
    fn compact_seq_rejects_gnu_unrepresentable_shapes() {
        assert!(CompactSeq::new(3, 1, 0).is_none());
        assert!(CompactSeq::new(3, 1, 2).is_none());
        assert!(CompactSeq::int_range(NA_INTEGER, 3).is_none());
        assert!(CompactSeq::int_range(3, NA_INTEGER).is_none());
        assert!(CompactSeq::new(2, i32::MAX, 1).is_none());
        assert!(CompactSeq::new(2, NA_INTEGER + 1, -1).is_none());
    }

    #[test]
    fn compact_seq_default_materialization_is_dense_and_exact() {
        let provider = CompactSeq::int_range(-2, 2).expect("valid range");
        let materialized = provider.materialize().expect("materialization");
        match materialized {
            RObject::Integer(values) => assert_eq!(values, vec![-2, -1, 0, 1, 2]),
            other => panic!("expected integer materialization, got {other:?}"),
        }
        assert!(materialization_is_valid(
            &provider,
            &provider.materialize().expect("again")
        ));
    }

    #[test]
    fn read_object_keeps_plain_borrow_and_reads_altrep_dense() {
        let plain = RObject::Integer(vec![7, 8]);
        let read = read_object(&plain).expect("plain read");
        assert!(matches!(read, ObjectRead::Borrowed(_)));
        assert!(matches!(read.as_object(), RObject::Integer(values) if values == &[7, 8]));

        let provider: Rc<dyn AltrepProvider> =
            Rc::new(CompactSeq::int_range(3, 5).expect("valid range"));
        let altrep = RObject::Altrep(provider);
        let read = read_object(&altrep).expect("altrep read");
        assert!(matches!(read, ObjectRead::Owned(_)));
        assert!(matches!(read.as_object(), RObject::Integer(values) if values == &[3, 4, 5]));
    }

    #[test]
    fn compact_seq_clone_shares_provider_identity() {
        let provider: Rc<dyn AltrepProvider> =
            Rc::new(CompactSeq::int_range(1, 2).expect("valid range"));
        let object = RObject::Altrep(provider.clone());
        let cloned = object.clone();
        match cloned {
            RObject::Altrep(copied) => assert!(Rc::ptr_eq(&copied, &provider)),
            other => panic!("expected ALTREP clone, got {other:?}"),
        }
    }

    #[test]
    fn uniform_numeric_read_widens_compact_integer_sequences() {
        let provider: Rc<dyn AltrepProvider> =
            Rc::new(CompactSeq::int_range(1, 3).expect("valid range"));
        let object = RObject::Altrep(provider);
        assert_eq!(vector_len(&object), Some(3));
        assert_eq!(int_elt(&object, 1), Some(2));
        assert_eq!(int_elements(&object), Some(vec![1, 2, 3]));
        assert_eq!(numeric_elements_as_real(&object), Some(vec![1.0, 2.0, 3.0]));
    }
}
