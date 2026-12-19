package com.rstudio.mobile.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.ui.input.key.*
import androidx.compose.foundation.focusGroup
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.zIndex
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.stringResource

@Composable
fun WorkspacePane(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Surface(modifier, shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerLowest, content = content)
}

internal fun outputFraction(current: Float, dy: Float, height: Float): Float =
    if (height <= 0f) current else (current - dy / height).coerceIn(.24f, .68f)

/** Protect both the editor toolbar and the supporting pane in a narrow tablet window. */
internal fun editorWidthRange(availableDp: Float): ClosedFloatingPointRange<Float> {
    if (availableDp <= 0f) return 0.5f..0.5f
    val minimum = (380f / availableDp).coerceIn(.38f, .5f)
    val maximum = (1f - 360f / availableDp).coerceIn(.5f, .75f)
    return minimum..maximum
}

// The grip extends into the panel margins, keeping a 48 dp target in a 32 dp gap.
private val gripTarget = 48.dp
private val paneGap = 32.dp
private val gripOverlap = (gripTarget - paneGap) / 2

@Composable
fun TabletWorkspace(
    modifier: Modifier = Modifier,
    editor: @Composable () -> Unit,
    tools: @Composable () -> Unit,
) {
    BoxWithConstraints(modifier) {
        val available = (maxWidth - paneGap).coerceAtLeast(1.dp)
        val range = editorWidthRange(available.value)
        var preferred by rememberSaveable { mutableFloatStateOf(.6f) }
        val fraction = preferred.coerceIn(range)
        val width = with(LocalDensity.current) { available.toPx() }
        Row(
            Modifier.fillMaxSize(),
            horizontalArrangement = Arrangement.spacedBy(-gripOverlap),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.width(available * fraction).fillMaxHeight()) { editor() }
            PaneDivider(fraction, range, width, Orientation.Horizontal) { preferred = it }
            Box(Modifier.weight(1f).fillMaxHeight()) { tools() }
        }
    }
}

@Composable
fun EditorWorkspace(
    modifier: Modifier = Modifier,
    keyboardOpen: Boolean,
    compact: Boolean,
    source: @Composable () -> Unit,
    output: @Composable (collapsed: Boolean, toggle: () -> Unit) -> Unit,
) {
    BoxWithConstraints(modifier.fillMaxSize()) {
        var fraction by rememberSaveable { mutableFloatStateOf(.36f) }
        var collapsed by rememberSaveable { mutableStateOf(false) }
        var outputFocused by remember { mutableStateOf(false) }
        val showOutput = if (compact) !keyboardOpen && maxHeight >= 400.dp else !keyboardOpen || outputFocused
        val minimized = compact && collapsed
        val typingInConsole = !compact && keyboardOpen && outputFocused
        val resizable = showOutput && !minimized && !typingInConsole
        val gap = if (resizable) paneGap else 8.dp
        val available = (maxHeight - gap).coerceAtLeast(1.dp)
        val minHeight = if (compact) 158.dp else 238.dp
        val lower = (minHeight / available).coerceIn(.24f, .68f)
        // Even at the top of the drag range leave space for the toolbar and code.
        val upper = (1f - 164.dp / available).coerceIn(lower, .68f)
        val visibleFraction = fraction.coerceIn(lower, upper)
        val height = with(LocalDensity.current) { available.toPx() }
        Column(
            Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.spacedBy(if (resizable) -gripOverlap else 0.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(Modifier.weight(1f).fillMaxWidth()) { source() }
            if (showOutput) {
                if (resizable) {
                    PaneDivider(visibleFraction, lower..upper, height, Orientation.Vertical) { fraction = it }
                } else {
                    Spacer(Modifier.height(gap))
                }
                val size = when {
                    minimized -> Modifier
                    typingInConsole -> Modifier.height(maxOf(available * .68f, minHeight).coerceAtMost(available))
                    else -> Modifier.height(available * visibleFraction)
                }
                WorkspacePane(size.fillMaxWidth().onFocusChanged { outputFocused = it.hasFocus }.focusGroup()) {
                    output(minimized) { collapsed = !collapsed }
                }
            }
        }
    }
}

@Composable
private fun PaneDivider(
    fraction: Float,
    range: ClosedFloatingPointRange<Float>,
    extent: Float,
    orientation: Orientation,
    onResize: (Float) -> Unit,
) {
    val horizontal = orientation == Orientation.Horizontal
    val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val label = stringResource(if (horizontal) Res.string.editor_width else Res.string.output_height)
    val interaction = remember { MutableInteractionSource() }
    val dragging by interaction.collectIsDraggedAsState()
    val length by animateDpAsState(if (dragging) 50.dp else 36.dp)
    val colors = MaterialTheme.colorScheme
    val color by animateColorAsState(if (dragging) colors.primary else colors.outline)
    // Accumulate every delta, including several delivered before the next composition.
    var value by remember(fraction) { mutableFloatStateOf(fraction) }
    fun resize(next: Float) {
        value = next.coerceIn(range)
        onResize(value)
    }
    val drag = rememberDraggableState { delta ->
        resize(if (horizontal) value + delta / extent else outputFraction(value, delta, extent))
    }
    val increase = if (!horizontal) Key.DirectionUp else if (rtl) Key.DirectionLeft else Key.DirectionRight
    val decrease = if (!horizontal) Key.DirectionDown else if (rtl) Key.DirectionRight else Key.DirectionLeft
    val target = if (horizontal) Modifier.size(gripTarget, 96.dp) else Modifier.size(96.dp, gripTarget)
    Box(
        target.zIndex(1f).draggable(drag, orientation, interactionSource = interaction, reverseDirection = horizontal && rtl)
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(fraction, range)
                setProgress { resize(it); true }
            }
            .onKeyEvent {
                if (it.type != KeyEventType.KeyDown) return@onKeyEvent false
                when (it.key) {
                    increase -> resize(value + .05f)
                    decrease -> resize(value - .05f)
                    else -> return@onKeyEvent false
                }
                true
            }
            .focusable(),
        contentAlignment = Alignment.Center,
    ) {
        val grip = if (horizontal) Modifier.size(4.dp, length) else Modifier.size(length, 4.dp)
        Box(grip.background(color, CircleShape))
    }
}
