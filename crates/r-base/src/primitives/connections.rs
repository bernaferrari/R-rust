use super::*;

mod binary;
mod compression;
mod copy;
mod dcf;
mod file_open;
mod fixed_text;
mod fs_ops;
mod input;
mod io_ops;
mod lifecycle;
mod position;
mod raw_conn;
mod readlines;
pub(super) mod scan;
mod sink;
mod state;
pub(super) mod table_header;
mod text_conn;
mod write_text;

pub use binary::{readbin_primitive, writebin_primitive};
use compression::finish_compressed_write;
pub use compression::{
    compressed_file_primitive, gzcon_primitive, mem_compress_primitive, mem_decompress_primitive,
};
pub use copy::{file_copy_primitive, file_rename_primitive};
pub use dcf::read_dcf_primitive;
use file_open::open_error;
pub use file_open::{file_primitive, flush_primitive, open_file_connection};
pub(super) use file_open::{is_incomplete_internal, isatty_internal, truncate_internal};
pub use fixed_text::{readchar_primitive, writechar_primitive};
pub use fs_ops::{file_exists_primitive, file_path_primitive, file_remove_primitive};
use input::FileInput;
pub(super) use input::{Request, read_window};
pub(super) use io_ops::connection_write_text;
use io_ops::write_text_payload;
pub use io_ops::{
    clear_push_back_internal, connection_write, push_back_internal, push_back_length_internal,
};
use lifecycle::{close_connection, open_connection};
pub use lifecycle::{
    close_primitive, isopen_primitive, open_connection_internal, pipe_primitive,
    standard_connection_primitive,
};
pub(super) use lifecycle::{ensure_file_read_open, unz_internal};
pub(super) use position::{
    connection_summary, get_all_connections, get_connection, is_seekable, seek,
};
pub use raw_conn::{
    collect_bin_args, rawconnection_primitive, rawconnectionvalue_primitive, scalar_usize,
};
pub use readlines::readlines_primitive;
use readlines::{read_lines_limit, text_line_records};
pub use scan::scan_primitive;
pub use sink::sink_primitive;
pub(super) use sink::{capture_output_builtin, sink_number};
pub(super) use state::connection_cell;
pub use state::{CompressionCodec, ConnCell, ConnKind, ConnState, is_connection, with_conn};
use state::{connection_external, connection_index, standard_connection_object};
use text_conn::make_text_connection;
pub(super) use text_conn::{text_connection, text_connection_value};
pub use write_text::{cat_internal_primitive, writelines_primitive};

#[cfg(test)]
mod stream_tests;
