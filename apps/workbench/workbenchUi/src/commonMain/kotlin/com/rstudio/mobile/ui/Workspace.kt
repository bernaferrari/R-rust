package com.rstudio.mobile.ui

import androidx.compose.foundation.background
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

/** Only the output header accepts vertical dragging. Both text areas keep their own scroll. */
@Composable
fun EditorWorkspace(
    modifier: Modifier = Modifier,
    keyboardOpen: Boolean,
    compact: Boolean,
    source: @Composable () -> Unit,
    output: @Composable (header: Modifier, collapsed: Boolean, toggle: () -> Unit) -> Unit,
) {
    BoxWithConstraints(modifier.fillMaxSize()) {
        var fraction by rememberSaveable { mutableFloatStateOf(.38f) }
        var collapsed by rememberSaveable { mutableStateOf(false) }
        var outputFocused by remember { mutableStateOf(false) }
        val showOutput = if (compact) !keyboardOpen && maxHeight >= 400.dp else !keyboardOpen || outputFocused
        val minimized = compact && collapsed
        val available = maxHeight
        // Keep the input reachable while a tablet keyboard covers the lower half.
        val typingInConsole = !compact && keyboardOpen && outputFocused
        val minHeight = if (compact) 166.dp else 238.dp
        val lower = (minHeight / available.coerceAtLeast(1.dp)).coerceIn(.24f, .68f)
        val visibleFraction = fraction.coerceAtLeast(lower)
        val height = with(LocalDensity.current) { available.toPx() }
        val drag = rememberDraggableState { dy ->
            fraction = outputFraction(fraction.coerceAtLeast(lower), dy, height).coerceAtLeast(lower)
        }
        val label = stringResource(Res.string.output_height)
        val header = if (minimized || typingInConsole) Modifier else Modifier
            .draggable(state = drag, orientation = Orientation.Vertical)
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(visibleFraction, lower..0.68f)
                setProgress { value ->
                    fraction = value.coerceIn(lower, .68f)
                    true
                }
            }
        Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            WorkspacePane(Modifier.weight(1f).fillMaxWidth(), source)
            if (showOutput) {
                val size = when {
                    minimized -> Modifier
                    typingInConsole -> Modifier.height(maxOf(available * .68f, minHeight).coerceAtMost((available - 8.dp).coerceAtLeast(0.dp)))
                    else -> Modifier.height(available * visibleFraction)
                }
                WorkspacePane(size.fillMaxWidth().onFocusChanged { outputFocused = it.hasFocus }.focusGroup()) {
                    Box {
                        output(header, minimized) { collapsed = !collapsed }
                        if (!minimized && !typingInConsole) Box(
                            Modifier.align(Alignment.TopCenter).padding(top = 5.dp).size(32.dp, 4.dp)
                                .background(MaterialTheme.colorScheme.outlineVariant, CircleShape)
                        )
                    }
                }
            }
        }
    }
}
