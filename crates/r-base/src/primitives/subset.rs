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
pub(super) use extract::{extract_element_at, extraction_type_name, recursive_index_step};
pub use extract::{extract_primitive, extract_primitive_with_dispatch};
pub use matrix::matrix_subset;
pub use positions::{coordinate_positions, extract_elements, extract_positions, subset_positions};
pub(super) use vector::{language_from_subset_list, parse_diag_dim};
pub use vector::{subset_impl, subset_primitive};
