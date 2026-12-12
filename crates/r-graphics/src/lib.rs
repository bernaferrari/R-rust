//! Graphics builtins exactly as GNU's grDevices/engine layer organizes
//! them — the device-state consumers extracted from the flat registry as
//! the first domain module of the r-base internal split.

#![forbid(unsafe_code)]

mod axis;
mod colors;
mod devices;
mod drawing;
mod grid;
mod par;
mod par_specify;
mod plots;
mod pretty;
mod raster;

pub use axis::axis_primitive;
pub use colors::*;
pub use devices::*;
pub use drawing::*;
pub use grid::grid_device;
pub use par::*;
pub use plots::*;
pub use pretty::*;
pub use raster::{raster_image_primitive, registered_raster};

/// Labels and ticks may extend into the current figure's margins. Record
/// both clip changes so replay and export use the same bounds as the device.
fn draw_in_margins(
    heap: &mut r_core::heap::Heap,
    operations: impl IntoIterator<Item = r_graphics_engine::DrawOperation>,
) {
    use r_graphics_engine::DrawOperation;
    let mut operations = operations.into_iter();
    let Some(first) = operations.next() else {
        return;
    };
    let figure = heap.graphics.layout.regions().figure.map(|v| v as f32);
    let scene = heap.graphics.scene_mut();
    let previous = scene
        .operations()
        .iter()
        .rev()
        .find_map(|op| match op {
            DrawOperation::Clip(rect) => Some(*rect),
            DrawOperation::Clear(_) => Some(None),
            _ => None,
        })
        .flatten();
    scene.push(DrawOperation::Clip(Some(figure)));
    scene.push(first);
    for operation in operations {
        scene.push(operation);
    }
    scene.push(DrawOperation::Clip(previous));
}
