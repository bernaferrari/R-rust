use crate::drawing::resolve_rcolor;
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{NA_INTEGER, RObject};
use r_core::prim::{eval_matched_args_dots, reals_of_value, vector_length};
use r_graphics_engine::{DrawTarget, RasterImage};

pub fn raster_image_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let (slots, _) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &[
            "image",
            "xleft",
            "ybottom",
            "xright",
            "ytop",
            "angle",
            "interpolate",
        ],
    )?;
    draw_raster(heap, interner, &slots, false)
}

pub fn registered_raster(
    heap: &mut Heap,
    interner: &SymbolInterner,
    slots: &[Option<ValueId>; 10],
) -> EvalResult {
    draw_raster(heap, interner, slots, true)
}

fn draw_raster(
    heap: &mut Heap,
    interner: &SymbolInterner,
    slots: &[Option<ValueId>],
    registered: bool,
) -> EvalResult {
    let image = slots[0].ok_or(EvalError::TypeError("invalid raster image"))?;
    let coord = |index: usize| reals_of_value(heap, slots[index].unwrap_or(ValueId::NIL));
    let coordinates = [coord(1)?, coord(2)?, coord(3)?, coord(4)?];
    if coordinates.iter().any(Vec::is_empty) {
        return Err(EvalError::TypeError("invalid rasterImage placement").into());
    }
    let angles = slots[5]
        .map(|value| reals_of_value(heap, value))
        .transpose()?;
    let angles = angles
        .as_deref()
        .filter(|angles| !angles.is_empty())
        .unwrap_or(&[0.0]);
    let interpolate = slots[6]
        .map(|value| reals_of_value(heap, value))
        .transpose()?;
    let interpolate = interpolate
        .as_deref()
        .filter(|values| !values.is_empty())
        .unwrap_or(&[1.0]);
    let count = coordinates.iter().map(Vec::len).max().unwrap_or(0);
    let image = decode_raster(heap, interner, image, count, registered)?;
    let mut transforms = Vec::with_capacity(count);
    for index in 0..count {
        let [left, bottom, right, top] = coordinates
            .each_ref()
            .map(|values| values[index % values.len()]);
        let (x, y) = heap.graphics.user_to_device(left, bottom);
        let (right, top) = heap.graphics.user_to_device(right, top);
        let angle = angles[index % angles.len()];
        if ![
            f64::from(x),
            f64::from(y),
            f64::from(right),
            f64::from(top),
            angle,
        ]
        .iter()
        .all(|x| x.is_finite())
        {
            if registered && angle.is_finite() {
                continue;
            }
            return Err(EvalError::TypeError("non-finite rasterImage placement").into());
        }
        let height = f64::from(image.height());
        let sx = (f64::from(right) - f64::from(x)) / f64::from(image.width());
        let sy = (f64::from(y) - f64::from(top)) / height;
        let (sin, cos) = angle.to_radians().sin_cos();
        transforms.push((
            index,
            [
                cos * sx,
                -sin * sx,
                sin * sy,
                cos * sy,
                f64::from(x) - sin * sy * height,
                f64::from(y) - cos * sy * height,
            ],
        ));
    }
    heap.graphics.begin_drawing();
    for (index, transform) in transforms {
        heap.graphics.scene_mut().draw_image(
            &image,
            transform,
            interpolate[index % interpolate.len()] != 0.0,
        );
        if heap.graphics.scene().overflowed() {
            break;
        }
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn decode_raster(
    heap: &Heap,
    interner: &SymbolInterner,
    image: ValueId,
    placements: usize,
    registered: bool,
) -> Result<RasterImage, EvalError> {
    let dimensions = get_attrib(heap, interner, image, "dim").and_then(|dim| heap.object(dim));
    let Some(RObject::Integer(dimensions)) = dimensions else {
        return Err(EvalError::TypeError(
            "raster image must be a two-dimensional matrix",
        ));
    };
    let [height, width] = dimensions.as_slice() else {
        return Err(EvalError::TypeError(
            "raster image must be a two-dimensional matrix",
        ));
    };
    let (width, height) = (
        usize::try_from(*width).unwrap_or(0),
        usize::try_from(*height).unwrap_or(0),
    );
    if width == 0 || height == 0 || width > u16::MAX as usize || height > u16::MAX as usize {
        return Err(EvalError::TypeError("invalid raster image dimensions"));
    }
    let length = width * height;
    if vector_length(heap, image) != Some(length) {
        return Err(EvalError::TypeError(
            "raster image dimensions do not match its data",
        ));
    }
    heap.check_allocation(
        length,
        placements
            .checked_add(1)
            .and_then(|n| n.checked_mul(4))
            .ok_or(EvalError::TypeError("raster image is too large"))?,
    )?;
    let inherits = |class| {
        get_attrib(heap, interner, image, "class").and_then(|id| heap.object(id)).is_some_and(|object| {
            matches!(object, RObject::String(names) if names.iter().any(|&name| interner.string_text(name) == class))
        })
    };
    let packed = inherits("nativeRaster");
    let row_major = registered || packed || inherits("raster");
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(length * 4)
        .map_err(|_| EvalError::TypeError("raster image is too large"))?;
    let object = heap
        .object(image)
        .ok_or(EvalError::TypeError("invalid raster image"))?;
    for row in 0..height {
        for column in 0..width {
            let index = if row_major {
                row * width + column
            } else {
                column * height + row
            };
            let rgba = match object {
                RObject::Integer(values) if packed => (values[index] as u32).to_le_bytes(),
                RObject::String(_) | RObject::Integer(_) if registered => {
                    crate::color_channels(heap, interner, image, index)?.map(|c| c as u8)
                }
                // RGBpar3 treats native numeric inputs as palette indices.
                // Public rasterImage converts ordinary matrices to grayscale.
                RObject::Logical(values) if registered => {
                    crate::colors::palette_channels(heap, values[index])?.map(|c| c as u8)
                }
                RObject::Real(values) if registered => {
                    let value = values[index];
                    let key = if value.is_finite() && value.abs() < 2147483648. {
                        value as i32
                    } else {
                        NA_INTEGER
                    };
                    crate::colors::palette_channels(heap, key)?.map(|c| c as u8)
                }
                RObject::Integer(values) | RObject::Logical(values) => {
                    if values[index] == NA_INTEGER {
                        [0; 4]
                    } else {
                        grayscale(f64::from(values[index]))?
                    }
                }
                RObject::Real(values) => grayscale(values[index])?,
                RObject::String(_) => resolve_rcolor(heap, interner, image, index)
                    .map_or([0; 4], |color| [color.r, color.g, color.b, color.a]),
                _ => {
                    return Err(EvalError::TypeError(
                        "raster image must be a color, numeric, or nativeRaster matrix",
                    ));
                }
            };
            pixels.extend_from_slice(&rgba);
        }
    }
    RasterImage::new(width as u32, height as u32, pixels)
        .map_err(|error| EvalError::Condition(error.to_string()))
}

fn grayscale(value: f64) -> Result<[u8; 4], EvalError> {
    if !value.is_finite() {
        return Ok([0; 4]);
    }
    if !(0.0..=1.0).contains(&value) {
        return Err(EvalError::TypeError(
            "numeric raster image values must be between 0 and 1",
        ));
    }
    let channel = (value * 255.0).round() as u8;
    Ok([channel, channel, channel, 255])
}
