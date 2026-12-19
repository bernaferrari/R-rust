package com.rstudio.mobile.ui

import org.jetbrains.compose.resources.decodeToImageBitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.OpenInFull
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.luminance
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rstudio.workbench.resources.*
import com.rstudio.mobile.runtime.PlotImage
import com.rstudio.mobile.util.AnsiPalette
import com.rstudio.mobile.util.AnsiParser

/** Keep results in sight while stepping through a script on a phone. */
@Composable
fun EditorOutput(
    console: String,
    plot: PlotImage?,
    isRunning: Boolean,
    modifier: Modifier,
    visible: Boolean,
    onConsole: () -> Unit,
    onPrompt: () -> Unit,
    onPlot: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    var expanded by rememberSaveable { mutableStateOf(true) }
    var showPlot by rememberSaveable { mutableStateOf(plot != null) }
    var seenPlot by rememberSaveable { mutableStateOf(plot?.id) }
    LaunchedEffect(plot?.id, isRunning) {
        if (isRunning) showPlot = false
        if (plot?.id != seenPlot) {
            showPlot = plot != null
            seenPlot = plot?.id
        }
    }
    if (!visible) return
    val displayingPlot = showPlot && plot != null
    val open = if (displayingPlot) onPlot else onConsole
    Column(if (expanded) modifier else Modifier.fillMaxWidth()) {
        HorizontalDivider()
        Row(
            Modifier.fillMaxWidth().background(colors.surfaceContainerLow),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Spacer(Modifier.width(12.dp))
            Icon(Icons.Default.Terminal, null, tint = colors.onSurfaceVariant, modifier = Modifier.size(20.dp))
            TextButton(onClick = { if (!displayingPlot && expanded) onConsole() else { showPlot = false; expanded = true } }) {
                Text(stringResource(Res.string.navigation_console), color = if (displayingPlot) colors.onSurfaceVariant else colors.primary)
            }
            if (plot != null) {
                TextButton(onClick = { if (displayingPlot && expanded) onPlot() else { showPlot = true; expanded = true } }) {
                    Text(stringResource(Res.string.navigation_plots), color = if (displayingPlot) colors.primary else colors.onSurfaceVariant)
                }
            }
            Spacer(Modifier.weight(1f))
            IconButton(onClick = open) {
                Icon(Icons.Default.OpenInFull, stringResource(Res.string.expand_output), Modifier.size(19.dp))
            }
            IconButton(onClick = { expanded = !expanded }) {
                Icon(if (expanded) Icons.Default.ExpandMore else Icons.Default.ExpandLess,
                    stringResource(if (expanded) Res.string.collapse_output else Res.string.show_output))
            }
        }
        if (expanded) {
            if (displayingPlot) {
                val bitmap = remember(plot.id) {
                    plot.pngBytes.decodeToImageBitmap()
                }
                if (bitmap != null) Image(
                    bitmap, stringResource(Res.string.plot_image_description, plot.width, plot.height),
                    Modifier.fillMaxSize().clickable(onClick = onPlot),
                )
            } else {
                val scroll = rememberScrollState()
                val palette = if (colors.surface.luminance() < 0.5f) AnsiPalette.dark else AnsiPalette.light
                val lines = remember(console, palette) { AnsiParser.parseLines(console.takeLast(3000), palette).takeLast(30) }
                LaunchedEffect(console, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
                Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(horizontal = 14.dp, vertical = 10.dp)) {
                    for (line in lines) Text(
                        line, fontFamily = FontFamily.Monospace, fontSize = 14.sp, lineHeight = 20.sp,
                        color = when {
                            line.text.startsWith("Error:") -> colors.error
                            line.text.startsWith("> ") || line.text.startsWith("+ ") -> colors.primary
                            else -> colors.onSurface
                        },
                    )
                    Row(
                        Modifier.fillMaxWidth().clickable(onClick = onPrompt).heightIn(min = 48.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("> ", fontFamily = FontFamily.Monospace, color = colors.primary)
                        Text(stringResource(Res.string.console_input_hint), color = colors.onSurfaceVariant,
                            fontFamily = FontFamily.Monospace, fontSize = 14.sp)
                    }
                }
            }
        }
    }
}
