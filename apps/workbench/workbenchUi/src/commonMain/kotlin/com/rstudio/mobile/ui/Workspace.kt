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
import androidx.compose.ui.platform.LocalDensity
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
        val gap = if (resizable) 48.dp else 8.dp
        val available = (maxHeight - gap).coerceAtLeast(1.dp)
        val minHeight = if (compact) 158.dp else 238.dp
        val lower = (minHeight / available).coerceIn(.24f, .68f)
        // Even at the top of the drag range leave space for the toolbar and code.
        val upper = (1f - 164.dp / available).coerceIn(lower, .68f)
        val visibleFraction = fraction.coerceIn(lower, upper)
        val height = with(LocalDensity.current) { available.toPx() }
        Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(Modifier.weight(1f).fillMaxWidth()) { source() }
            if (showOutput) {
                if (resizable) {
                    PaneDivider(visibleFraction, lower..upper, height) { fraction = it }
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
    height: Float,
    onResize: (Float) -> Unit,
) {
    val label = stringResource(Res.string.output_height)
    val interaction = remember { MutableInteractionSource() }
    val dragging by interaction.collectIsDraggedAsState()
    val width by animateDpAsState(if (dragging) 60.dp else 42.dp)
    val colors = MaterialTheme.colorScheme
    val color by animateColorAsState(if (dragging) colors.primary else colors.outline)
    // Accumulate every delta, including several delivered before the next composition.
    var value by remember(fraction) { mutableFloatStateOf(fraction) }
    fun resize(next: Float) {
        value = next.coerceIn(range)
        onResize(value)
    }
    val drag = rememberDraggableState { dy -> resize(outputFraction(value, dy, height)) }
    Box(
        Modifier.size(160.dp, 48.dp)
            .draggable(drag, Orientation.Vertical, interactionSource = interaction)
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(fraction, range)
                setProgress { resize(it); true }
            }
            .onKeyEvent {
                if (it.type != KeyEventType.KeyDown) return@onKeyEvent false
                when (it.key) {
                    Key.DirectionUp -> resize(value + .05f)
                    Key.DirectionDown -> resize(value - .05f)
                    else -> return@onKeyEvent false
                }
                true
            }
            .focusable(),
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(width, 4.dp).background(color, CircleShape))
    }
}
