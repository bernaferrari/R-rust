// Compact in small blocks so the inner loop can advance the write
// position without branching on each flag. The caller decides whether
// missing flags disappear (which) or produce a missing element ([).
pub(super) fn compact_mask<T: Copy + Default>(
    heap: &r_core::heap::Heap,
    mask: &[i32],
    keep: impl Fn(i32) -> bool,
    select: impl Fn(usize, i32) -> T,
) -> Result<Vec<T>, r_core::eval::EvalError> {
    let count = mask.iter().map(|&flag| usize::from(keep(flag))).sum();
    heap.check_allocation(count, size_of::<T>())?;
    let mut out = Vec::with_capacity(count);
    let mut block = [T::default(); 64];
    for (i, flags) in mask.chunks(64).enumerate() {
        let mut used = 0;
        for (j, &flag) in flags.iter().enumerate() {
            block[used] = select(i * 64 + j, flag);
            used += usize::from(keep(flag));
        }
        out.extend_from_slice(&block[..used]);
    }
    Ok(out)
}

mod array;
mod call;
mod dataframe;
mod extract;
mod matrix;
mod positions;
mod vector;

pub use call::extract_s3_dispatch;
pub(super) use call::{is_missing_arg, prepare_first_operand};
pub(super) use dataframe::make_unique_names;
pub use dataframe::{data_frame_matrix_subset, interner_na_string};
pub(super) use extract::{
    array_element_offset, extract_element_at, extraction_type_name, recursive_index_step,
};
pub use extract::{extract_primitive, extract_primitive_with_dispatch};
pub use matrix::matrix_subset;
pub use positions::{coordinate_positions, extract_elements, extract_positions, subset_positions};
pub(super) use vector::{language_from_subset_list, parse_diag_dim};
pub use vector::{subset_impl, subset_primitive};
