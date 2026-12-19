package com.rstudio.mobile.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rstudio.mobile.components.consoleLineColor
import com.rstudio.mobile.runtime.PlotImage
import com.rstudio.mobile.ui.icons.RoundedExpandLess
import com.rstudio.mobile.ui.icons.RoundedExpandMore
import com.rstudio.mobile.ui.icons.RoundedKeyboard
import com.rstudio.mobile.ui.icons.RoundedOpenInFull
import com.rstudio.mobile.ui.icons.RoundedTerminal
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
    collapsed: Boolean,
    toggle: () -> Unit,
    showPlot: Boolean,
    onSelectOutput: (Boolean) -> Unit,
    onConsole: () -> Unit,
    onPrompt: () -> Unit,
    onPlot: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val displayingPlot = showPlot && plot != null
    Column {
        Row(
            Modifier.fillMaxWidth().padding(start = 6.dp, end = 6.dp, top = if (collapsed) 2.dp else 8.dp, bottom = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val consoleLabel = stringResource(Res.string.navigation_console)
            if (plot == null) {
                Row(Modifier.weight(1f).heightIn(min = 48.dp).clip(CircleShape)
                    .clickable { if (collapsed) toggle() else onConsole() }.padding(start = 10.dp),
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)) {
                    Icon(RoundedTerminal, null, Modifier.size(20.dp), tint = colors.onSurfaceVariant)
                    Text(consoleLabel, style = MaterialTheme.typography.titleMedium)
                    if (isRunning) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                }
            } else {
                Row(Modifier.weight(1f).selectableGroup().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    PaneTab(consoleLabel, !displayingPlot) {
                        onSelectOutput(false)
                        if (collapsed) toggle()
                    }
                    PaneTab(stringResource(Res.string.navigation_plots), displayingPlot) {
                        onSelectOutput(true)
                        if (collapsed) toggle()
                    }
                }
            }
            IconButton(onClick = if (displayingPlot) onPlot else onConsole) {
                Icon(RoundedOpenInFull, stringResource(Res.string.expand_output), Modifier.size(18.dp), tint = colors.onSurfaceVariant)
            }
            IconButton(onClick = toggle) {
                Icon(if (collapsed) RoundedExpandLess else RoundedExpandMore,
                    stringResource(if (collapsed) Res.string.show_output else Res.string.collapse_output), tint = colors.onSurfaceVariant)
            }
        }
        if (collapsed) return@Column
        if (displayingPlot) {
            val bitmap = remember(plot.id) { plot.pngBytes.decodeToImageBitmap() }
            Image(bitmap, stringResource(Res.string.plot_image_description, plot.width, plot.height),
                Modifier.fillMaxSize().clickable(onClick = onPlot).padding(horizontal = 14.dp, vertical = 8.dp))
        } else {
            val scroll = rememberScrollState()
            val horizontal = rememberScrollState()
            LaunchedEffect(console) { horizontal.scrollTo(0) }
            val palette = if (colors.surface.luminance() < 0.5f) AnsiPalette.dark else AnsiPalette.light
            val lines = remember(console, palette) { AnsiParser.parseLines(console.takeLast(3000), palette).takeLast(30) }
            LaunchedEffect(console, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
            SelectionContainer(Modifier.weight(1f).fillMaxWidth()) {
                Column(
                    Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 4.dp)
                        .verticalScroll(scroll).horizontalScroll(horizontal),
                ) {
                    for (line in lines) Text(
                        line, fontFamily = FontFamily.Monospace, fontSize = 14.sp, lineHeight = 20.sp,
                        color = colors.consoleLineColor(line.text),
                    )
                }
            }
            HorizontalDivider(Modifier.padding(horizontal = 16.dp), color = colors.outlineVariant.copy(alpha = .55f))
            Row(
                Modifier.fillMaxWidth()
                    .clickable(enabled = !isRunning, onClick = onPrompt).heightIn(min = 48.dp).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(">", color = colors.primary, fontFamily = FontFamily.Monospace)
                Text(stringResource(Res.string.console_input_hint), Modifier.weight(1f), color = colors.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium)
                Icon(RoundedKeyboard, null, tint = colors.onSurfaceVariant)
            }
        }
    }
}
