package com.rstudio.mobile.components

import org.jetbrains.compose.resources.decodeToImageBitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.FileDownload
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.ZoomIn
import androidx.compose.material.icons.filled.ZoomOut
import androidx.compose.material3.TextButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import org.jetbrains.compose.resources.pluralStringResource
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*
import com.rstudio.mobile.runtime.PlotImage
import kotlin.math.roundToInt

private const val PLOT_ZOOM_STEP = 1.25f

@Composable
fun PlotView(
    plot: PlotImage?,
    plots: List<PlotImage>,
    isRunning: Boolean,
    onRender: () -> Unit,
    onSelect: (Long) -> Unit,
    onExport: () -> Unit,
    onShare: () -> Unit,
) {
    val bitmap = remember(plot?.id) { plot?.pngBytes?.let { it.decodeToImageBitmap() } }
    var size by remember { mutableStateOf(IntSize.Zero) }
    var view by remember(plot?.id, size) {
        mutableStateOf(PlotViewport(size.width, size.height, bitmap?.width ?: 1, bitmap?.height ?: 1))
    }
    val scale = view.scale
    val zoomDescription = stringResource(Res.string.plot_zoom_percent, (scale * 100).roundToInt())
    val actionModifier = Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)

    Column(Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f).padding(end = 8.dp)) {
                Text(stringResource(Res.string.plots_title), style = MaterialTheme.typography.titleLarge)
                Text(
                    pluralStringResource(Res.plurals.plot_session_count, plots.size, plots.size),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            TextButton(onClick = onRender, enabled = !isRunning) {
                Text(stringResource(Res.string.plot_render))
            }
        }
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())
                .padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(
                onClick = { view = view.transform(zoom = 1f / PLOT_ZOOM_STEP) },
                enabled = plot != null && scale > MIN_PLOT_SCALE,
                modifier = actionModifier.semantics { stateDescription = zoomDescription },
            ) {
                Icon(Icons.Default.ZoomOut, contentDescription = stringResource(Res.string.plot_zoom_out))
            }
            Text(zoomDescription, style = MaterialTheme.typography.labelMedium)
            IconButton(
                onClick = { view = view.transform(zoom = PLOT_ZOOM_STEP) },
                enabled = plot != null && scale < MAX_PLOT_SCALE,
                modifier = actionModifier.semantics { stateDescription = zoomDescription },
            ) {
                Icon(Icons.Default.ZoomIn, contentDescription = stringResource(Res.string.plot_zoom_in))
            }
            IconButton(onClick = { view = view.reset() }, enabled = plot != null, modifier = actionModifier) {
                Icon(Icons.Default.Refresh, contentDescription = stringResource(Res.string.plot_reset_zoom))
            }
            IconButton(onClick = onExport, enabled = plot != null, modifier = actionModifier) {
                Icon(Icons.Default.FileDownload, contentDescription = stringResource(Res.string.plot_export_png))
            }
            IconButton(onClick = onShare, enabled = plot != null, modifier = actionModifier) {
                Icon(Icons.Default.Share, contentDescription = stringResource(Res.string.plot_share))
            }
        }
        if (plots.size > 1) {
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                plots.forEachIndexed { index, item ->
                    androidx.compose.material3.FilterChip(
                        selected = item.id == plot?.id,
                        onClick = { onSelect(item.id) },
                        label = { Text(stringResource(Res.string.plot_history_item, index + 1)) },
                    )
                }
            }
        }
        if (bitmap == null) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(stringResource(Res.string.plot_empty_state), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        } else {
            val description = stringResource(
                Res.string.plot_image_description,
                plot?.width ?: bitmap.width,
                plot?.height ?: bitmap.height,
            )
            val viewportDescription = plotPositionDescription(view, zoomDescription)
            val directions = listOf(
                PlotDirection.Left to stringResource(Res.string.plot_pan_left),
                PlotDirection.Right to stringResource(Res.string.plot_pan_right),
                PlotDirection.Up to stringResource(Res.string.plot_pan_up),
                PlotDirection.Down to stringResource(Res.string.plot_pan_down),
            )
            fun move(direction: PlotDirection): Boolean {
                val next = view.pan(direction)
                if (next == view) return false
                view = next
                return true
            }
            val actions = directions.mapNotNull { (direction, label) ->
                if (view.pan(direction) == view) null
                else CustomAccessibilityAction(label) { move(direction) }
            }
            var focused by remember { mutableStateOf(false) }
            val ring = if (focused) Modifier.border(2.dp, MaterialTheme.colorScheme.primary) else Modifier
            // Keep the focus and accessibility bounds fixed on the viewport.
            // Only the image inside it is scaled or translated.
            Box(
                modifier = Modifier.fillMaxSize().onSizeChanged { size = it }
                    .clipToBounds().then(ring)
                    .semantics {
                        role = Role.Image
                        contentDescription = description
                        stateDescription = viewportDescription
                        customActions = actions
                    }
                    .onFocusChanged { focused = it.isFocused }
                    .onPreviewKeyEvent { event ->
                        if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                        when (event.key) {
                            Key.DirectionLeft -> move(PlotDirection.Left)
                            Key.DirectionRight -> move(PlotDirection.Right)
                            Key.DirectionUp -> move(PlotDirection.Up)
                            Key.DirectionDown -> move(PlotDirection.Down)
                            else -> false
                        }
                    }
                    .focusable()
                    .pointerInput(plot?.id, size) {
                        detectTransformGestures { _, pan, zoom, _ ->
                            view = view.transform(zoom, pan.x, pan.y)
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Image(
                    bitmap = bitmap,
                    contentDescription = null,
                    modifier = Modifier.fillMaxSize(PLOT_FRACTION).graphicsLayer(
                        scaleX = scale,
                        scaleY = scale,
                        translationX = view.offsetX,
                        translationY = view.offsetY,
                    ),
                    contentScale = ContentScale.Fit,
                )
            }
        }
    }
}

@Composable
private fun plotPositionDescription(view: PlotViewport, zoom: String): String {
    val x = view.horizontalPercent
    val y = view.verticalPercent
    return when {
        x != null && y != null -> stringResource(Res.string.plot_position_both, zoom, x, y)
        x != null -> stringResource(Res.string.plot_position_horizontal, zoom, x)
        y != null -> stringResource(Res.string.plot_position_vertical, zoom, y)
        else -> zoom
    }
}
