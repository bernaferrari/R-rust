package com.rstudio.mobile.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ShowChart
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rstudio.mobile.runtime.PlotImage
import com.rstudio.mobile.util.AnsiPalette
import com.rstudio.mobile.util.AnsiParser
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.decodeToImageBitmap
import org.jetbrains.compose.resources.stringResource

@Composable
fun EditorOutput(
    console: String,
    plot: PlotImage?,
    isRunning: Boolean,
    header: Modifier,
    collapsed: Boolean,
    toggle: () -> Unit,
    onConsole: () -> Unit,
    onPrompt: () -> Unit,
    onPlot: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    var showPlot by rememberSaveable { mutableStateOf(plot != null) }
    var seenPlot by rememberSaveable { mutableStateOf(plot?.id) }
    LaunchedEffect(plot?.id, isRunning) {
        if (isRunning) showPlot = false
        if (plot?.id != seenPlot) {
            showPlot = plot != null
            seenPlot = plot?.id
        }
    }
    val displayingPlot = showPlot && plot != null
    Column {
        Row(
            header.fillMaxWidth().padding(start = 12.dp, end = 6.dp, top = if (collapsed) 4.dp else 12.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val consoleLabel = stringResource(Res.string.navigation_console)
            if (plot == null) {
                Row(Modifier.weight(1f).heightIn(min = 48.dp).clip(CircleShape)
                    .clickable { if (collapsed) toggle() else onConsole() }.padding(start = 4.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                    Icon(Icons.Rounded.Terminal, null, tint = colors.primary)
                    Text(consoleLabel, style = MaterialTheme.typography.titleMedium)
                    if (isRunning) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                }
            } else {
                Row(Modifier.weight(1f).selectableGroup().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    PaneTab(consoleLabel, false, !displayingPlot, icon = Icons.Rounded.Terminal) {
                        showPlot = false
                        if (collapsed) toggle()
                    }
                    PaneTab(stringResource(Res.string.navigation_plots), true, displayingPlot, icon = Icons.AutoMirrored.Rounded.ShowChart) {
                        showPlot = true
                        if (collapsed) toggle()
                    }
                }
            }
            IconButton(onClick = if (displayingPlot) onPlot else onConsole) {
                Icon(Icons.Rounded.OpenInFull, stringResource(Res.string.expand_output), Modifier.size(19.dp))
            }
            IconButton(onClick = toggle) {
                Icon(if (collapsed) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                    stringResource(if (collapsed) Res.string.show_output else Res.string.collapse_output))
            }
        }
        if (collapsed) return@Column
        if (displayingPlot) {
            val bitmap = remember(plot.id) { plot.pngBytes.decodeToImageBitmap() }
            Image(bitmap, stringResource(Res.string.plot_image_description, plot.width, plot.height),
                Modifier.fillMaxSize().clickable(onClick = onPlot).padding(bottom = 8.dp))
        } else {
            val scroll = rememberScrollState()
            val palette = if (colors.surface.luminance() < 0.5f) AnsiPalette.dark else AnsiPalette.light
            val lines = remember(console, palette) { AnsiParser.parseLines(console.takeLast(3000), palette).takeLast(30) }
            LaunchedEffect(console, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
            SelectionContainer(Modifier.weight(1f).fillMaxWidth()) {
                Column(Modifier.fillMaxSize().verticalScroll(scroll).padding(horizontal = 16.dp, vertical = 4.dp)) {
                    for (line in lines) Text(
                        line, fontFamily = FontFamily.Monospace, fontSize = 14.sp, lineHeight = 20.sp,
                        color = when {
                            line.text.startsWith("Error:") -> colors.error
                            line.text.startsWith("> ") || line.text.startsWith("+ ") -> colors.primary
                            else -> colors.onSurface
                        },
                    )
                }
            }
            Row(
                Modifier.padding(10.dp).fillMaxWidth().clip(CircleShape).background(colors.surfaceContainer)
                    .clickable(enabled = !isRunning, onClick = onPrompt).heightIn(min = 48.dp).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(">", color = colors.primary, fontFamily = FontFamily.Monospace)
                Text(stringResource(Res.string.console_input_hint), Modifier.weight(1f), color = colors.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium)
                Icon(Icons.Rounded.Keyboard, null, tint = colors.onSurfaceVariant)
            }
        }
    }
}
