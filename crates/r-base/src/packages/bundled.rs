use r_core::env;
use r_core::eval::{EvalError, EvalResult, eval};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

/// Load the bundled grid closures on first use. Publish the namespace only
/// after every binding has been installed, so a failed load is retryable.
pub(crate) fn load_grid_namespace(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    let base = heap.packages.base_namespace_id.unwrap_or(ValueId::BASE_ENV);
    let roots = heap.eval.eval_roots.frame();
    let ns = roots.protect(env::new_environment(heap, base));
    for source in [
        include_str!("../assets/grid/grid.R"),
        include_str!("../assets/grid/metrics.R"),
        include_str!("../assets/grid/just.R"),
        include_str!("../assets/grid/shapes.R"),
        include_str!("../assets/grid/trees.R"),
        include_str!("../assets/grid/viewports.R"),
        include_str!("../assets/grid/compositing.R"),
    ] {
        let expressions = r_core::parser::parse_native_expressions(source, heap, interner)
            .map_err(|err| EvalError::Condition(format!("parsing grid: {err}")))?;
        for &expr in &expressions {
            roots.protect(expr);
        }
        for expr in expressions {
            eval(heap, interner, expr, ns)?;
        }
    }
    let exports = roots.protect(env::new_environment(heap, ValueId::EMPTY_ENV));
    for name in [
        "unit",
        "is.unit",
        "gpar",
        "is.gpar",
        "grob",
        "is.grob",
        "grid.newpage",
        "grid.draw",
        "grid.pretty",
        "get.gpar",
        "convertUnit",
        "convertX",
        "convertY",
        "convertWidth",
        "convertHeight",
        "current.rotation",
        "current.transform",
        "deviceLoc",
        "deviceDim",
        "print.unit",
        "as.character.unit",
        "print.gpar",
        "stringWidth",
        "stringHeight",
        "grobWidth",
        "grobHeight",
        "circleGrob",
        "grid.circle",
        "rectGrob",
        "textGrob",
        "grid.rect",
        "grid.text",
        "viewport",
        "pushViewport",
        "popViewport",
        "vpPath",
        "upViewport",
        "downViewport",
        "seekViewport",
        "grid.layout",
        "gList",
        "gTree",
        "grobTree",
        "gPath",
        "getGrob",
        "editGrob",
        "editDetails",
        // Unit algebra, metrics, arrows, and display-list/S3 hooks
        "unitType",
        "unit.c",
        "unit.rep",
        "unit.length",
        "unit.pmin",
        "unit.pmax",
        "unit.psum",
        "absolute.size",
        "convertNative",
        "grid.convert",
        "grid.convertX",
        "grid.convertY",
        "grid.convertWidth",
        "grid.convertHeight",
        "arrow",
        "grid.display.list",
        "engine.display.list",
        "grid.DLapply",
        "grid.refresh",
        "drawDetails",
        "draw.details",
        "preDrawDetails",
        "postDrawDetails",
        "validDetails",
        "widthDetails",
        "heightDetails",
        "ascentDetails",
        "descentDetails",
        "xDetails",
        "yDetails",
        "makeContent",
        "makeContext",
        "forceGrob",
        "grid.force",
        "grid.revert",
        "stringAscent",
        "stringDescent",
        "grobAscent",
        "grobDescent",
        "grobX",
        "grobY",
        "calcStringMetric",
        "isClosed",
        "arcCurvature",
        "resolveRasterSize",
        "gridCoords",
        "emptyCoords",
        "isEmptyCoords",
        "gridGrobCoords",
        "emptyGrobCoords",
        "gridGTreeCoords",
        "emptyGTreeCoords",
        "grobCoords",
        "grobPoints",
        // Shapes, primitives, axes, frames, and legends
        "nullGrob",
        "grid.null",
        "linesGrob",
        "grid.lines",
        "polylineGrob",
        "grid.polyline",
        "segmentsGrob",
        "grid.segments",
        "polygonGrob",
        "grid.polygon",
        "pathGrob",
        "grid.path",
        "pointsGrob",
        "grid.points",
        "roundrectGrob",
        "grid.roundrect",
        "moveToGrob",
        "grid.move.to",
        "lineToGrob",
        "grid.line.to",
        "clipGrob",
        "grid.clip",
        "arrowsGrob",
        "grid.arrows",
        "bezierGrob",
        "grid.bezier",
        "curveGrob",
        "grid.curve",
        "xsplineGrob",
        "grid.xspline",
        "rasterGrob",
        "grid.raster",
        "functionGrob",
        "grid.function",
        "recordGrob",
        "grid.record",
        "delayGrob",
        "grid.delay",
        "grid.grob",
        "grid.copy",
        "grid.collection",
        "grid.abline",
        "grid.grill",
        "xaxisGrob",
        "grid.xaxis",
        "yaxisGrob",
        "grid.yaxis",
        "frameGrob",
        "grid.frame",
        "placeGrob",
        "grid.place",
        "packGrob",
        "grid.pack",
        "legendGrob",
        "grid.legend",
        // Grob trees, editing, and listings
        "grobName",
        "childNames",
        "setChildren",
        "addGrob",
        "removeGrob",
        "setGrob",
        "reorderGrob",
        "gEdit",
        "gEditList",
        "applyEdit",
        "applyEdits",
        "getNames",
        "grid.get",
        "grid.edit",
        "grid.gedit",
        "grid.gget",
        "grid.add",
        "grid.remove",
        "grid.gremove",
        "grid.set",
        "grid.reorder",
        "grid.grep",
        "nestedListing",
        "pathListing",
        "grobPathListing",
        "grid.ls",
        "grid.grab",
        "grid.grabExpr",
        // Viewports, layouts, and justification helpers
        "vpList",
        "vpStack",
        "vpTree",
        "plotViewport",
        "dataViewport",
        "current.vpPath",
        "current.viewport",
        "current.vpTree",
        "current.parent",
        "depth",
        "explode",
        "editViewport",
        "viewport.layout",
        "viewport.transform",
        "layout.widths",
        "layout.heights",
        "layoutRegion",
        "push.viewport",
        "pop.viewport",
        "showViewport",
        "grid.show.viewport",
        "grid.show.layout",
        "valid.just",
        "resolveHJust",
        "resolveVJust",
        // Compositing, gradients, patterns, masks, paths, transforms, glyphs, curves, and demos
        "as.mask",
        "as.path",
        "linearGradient",
        "radialGradient",
        "pattern",
        "strokeGrob",
        "grid.stroke",
        "fillGrob",
        "grid.fill",
        "fillStrokeGrob",
        "grid.fillStroke",
        "groupGrob",
        "grid.group",
        "defineGrob",
        "grid.define",
        "useGrob",
        "grid.use",
        "groupTranslate",
        "groupScale",
        "groupRotate",
        "groupShear",
        "groupFlip",
        "defnTranslate",
        "defnScale",
        "defnRotate",
        "useTranslate",
        "useScale",
        "useRotate",
        "viewportTranslate",
        "viewportScale",
        "viewportRotate",
        "viewportTransform",
        "glyphGrob",
        "grid.glyph",
        "bezierPoints",
        "xsplinePoints",
        "grid.cap",
        "grid.locator",
        "showGrob",
        "grid.strip",
        "grid.panel",
        "grid.multipanel",
        "grid.plot.and.legend",
        "layout.torture",
    ] {
        let sym = interner.intern_symbol(name);
        if env::lookup_in_frame(heap, ns, sym).is_none() {
            return Err(EvalError::Condition(format!("missing grid export '{name}'")).into());
        }
        let target = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
        env::define(heap, exports, sym, target)
            .map_err(|err| EvalError::Condition(format!("loading grid namespace: {err:?}")))?;
    }
    let s3_table = roots.protect(env::new_environment(heap, ValueId::EMPTY_ENV));
    for method in [
        "Ops.unit",
        "[.unit",
        "as.character.unit",
        "print.unit",
        "print.gpar",
        "fillGrob.grob",
        "fillGrob.GridPath",
        "strokeGrob.grob",
        "strokeGrob.GridPath",
        "fillStrokeGrob.grob",
        "fillStrokeGrob.GridPath",
        "labelGrob.grob",
        "labelGrob.gTree",
        "drawDetails.grob",
        "preDrawDetails.grob",
        "postDrawDetails.grob",
        "validDetails.grob",
        "widthDetails.grob",
        "heightDetails.grob",
        "ascentDetails.grob",
        "descentDetails.grob",
        "xDetails.grob",
        "yDetails.grob",
        "makeContent.grob",
        "makeContext.grob",
        "depth.viewport",
        "depth.vpPath",
        "depth.vpList",
        "depth.vpStack",
        "depth.vpTree",
        "explode.character",
        "explode.path",
    ] {
        let sym = interner.intern_symbol(method);
        if let Some(binding) = env::lookup_in_frame(heap, ns, sym) {
            let _ = env::define(heap, s3_table, sym, binding.value);
        }
    }
    let s3_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let _ = env::define(heap, ns, s3_sym, s3_table);
    let pkg_name_sym = interner.intern_symbol(".packageName");
    let pkg_name_val = heap.alloc(RObject::String(vec![interner.intern_string("grid")]));
    let _ = env::define(heap, ns, pkg_name_sym, pkg_name_val);
    // Register grid's S3 method for utils::str on "arrow" objects (PR#19001).
    let str_arrow_sym = interner.intern_symbol("str.arrow");
    if let Some(binding) = env::lookup_in_frame(heap, ns, str_arrow_sym)
        && let Some(&utils_ns) = heap.packages.package_registry.get("utils")
        && let Some(tbl_binding) = env::lookup_in_frame(heap, utils_ns, s3_sym)
    {
        let _ = env::define(heap, tbl_binding.value, str_arrow_sym, binding.value);
    }
    for frame in [exports, ns] {
        env::lock_all_bindings(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading grid namespace: {err:?}")))?;
        env::lock_environment(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading grid namespace: {err:?}")))?;
    }
    let runtime = heap
        .packages
        .namespace_runtime
        .entry("grid".to_owned())
        .or_default();
    runtime.rebuild_on_unload = true;
    runtime.namespace_env = Some(ns);
    runtime.exports_env = Some(exports);
    heap.register_loaded_namespace("grid", ns);
    Ok(ns)
}

/// Load the bundled sequential `parallel` namespace on first use.
pub(crate) fn load_parallel_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> EvalResult {
    if let Some(ns) = heap
        .packages
        .namespace_runtime
        .get("parallel")
        .and_then(|runtime| runtime.namespace_env)
    {
        heap.register_loaded_namespace("parallel", ns);
        return Ok(ns);
    }
    let base = heap.packages.base_namespace_id.unwrap_or(ValueId::BASE_ENV);
    let roots = heap.eval.eval_roots.frame();
    let ns = roots.protect(env::new_environment(heap, base));
    let source = include_str!("../assets/parallel/parallel.R");
    let expressions = r_core::parser::parse_native_expressions(source, heap, interner)
        .map_err(|err| EvalError::Condition(format!("parsing parallel: {err}")))?;
    for &expr in &expressions {
        roots.protect(expr);
    }
    for expr in expressions {
        eval(heap, interner, expr, ns)?;
    }
    let exports = roots.protect(env::new_environment(heap, ValueId::EMPTY_ENV));
    for name in [
        "closeNode",
        "clusterApply",
        "clusterApplyLB",
        "clusterCall",
        "clusterEvalQ",
        "clusterExport",
        "clusterMap",
        "clusterSetRNGStream",
        "clusterSplit",
        "detectCores",
        "getDefaultCluster",
        "makeCluster",
        "makeForkCluster",
        "makePSOCKcluster",
        "mc.reset.stream",
        "mcMap",
        "mcaffinity",
        "mccollect",
        "mclapply",
        "mcmapply",
        "mcparallel",
        "nextRNGStream",
        "nextRNGSubStream",
        "parApply",
        "parCapply",
        "parLapply",
        "parLapplyLB",
        "parRapply",
        "parSapply",
        "parSapplyLB",
        "pvec",
        "recvData",
        "recvOneData",
        "registerClusterType",
        "sendData",
        "setDefaultCluster",
        "splitIndices",
        "stopCluster",
    ] {
        let sym = interner.intern_symbol(name);
        if env::lookup_in_frame(heap, ns, sym).is_none() {
            return Err(EvalError::Condition(format!("missing parallel export '{name}'")).into());
        }
        let target = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
        env::define(heap, exports, sym, target)
            .map_err(|err| EvalError::Condition(format!("loading parallel namespace: {err:?}")))?;
    }
    let pkg_name_sym = interner.intern_symbol(".packageName");
    let pkg_name_val = heap.alloc(RObject::String(vec![interner.intern_string("parallel")]));
    let _ = env::define(heap, ns, pkg_name_sym, pkg_name_val);
    let s3_sym = interner.intern_symbol(".__S3MethodsTable__.");
    let s3_table = env::new_environment(heap, ValueId::EMPTY_ENV);
    let _ = env::define(heap, ns, s3_sym, s3_table);
    for frame in [exports, ns] {
        env::lock_all_bindings(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading parallel namespace: {err:?}")))?;
        env::lock_environment(heap, frame)
            .map_err(|err| EvalError::Condition(format!("loading parallel namespace: {err:?}")))?;
    }
    let runtime = heap
        .packages
        .namespace_runtime
        .entry("parallel".to_owned())
        .or_default();
    runtime.rebuild_on_unload = true;
    runtime.namespace_env = Some(ns);
    runtime.exports_env = Some(exports);
    heap.register_loaded_namespace("parallel", ns);
    Ok(ns)
}
