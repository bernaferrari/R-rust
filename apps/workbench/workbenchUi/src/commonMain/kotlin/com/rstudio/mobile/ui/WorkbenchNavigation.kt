@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ShowChart
import androidx.compose.material.icons.automirrored.rounded.HelpOutline
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.StringResource
import org.jetbrains.compose.resources.stringResource

enum class Destination(val labelRes: StringResource, val icon: ImageVector) {
    Editor(Res.string.navigation_editor, Icons.Rounded.Code),
    Console(Res.string.navigation_console, Icons.Rounded.Terminal),
    Inspect(Res.string.navigation_inspect, Icons.Rounded.Widgets),
    Files(Res.string.navigation_files, Icons.Rounded.Folder),
}

enum class InspectTab(val labelRes: StringResource, val icon: ImageVector) {
    Data(Res.string.navigation_data, Icons.Rounded.TableChart),
    Plots(Res.string.navigation_plots, Icons.AutoMirrored.Rounded.ShowChart),
    Environment(Res.string.navigation_environment, Icons.Rounded.Layers),
    Packages(Res.string.navigation_packages, Icons.Rounded.Inventory2),
    Help(Res.string.navigation_help, Icons.AutoMirrored.Rounded.HelpOutline),
}

@Composable
fun WorkbenchNavigationBar(selected: Destination, onSelect: (Destination) -> Unit) {
    BoxWithConstraints {
        val horizontal = maxWidth >= 600.dp
        ShortNavigationBar(containerColor = MaterialTheme.colorScheme.background) {
            Destination.entries.forEach { item ->
                ShortNavigationBarItem(
                    selected = selected == item,
                    onClick = { onSelect(item) },
                    icon = { Icon(item.icon, null) },
                    label = { Text(stringResource(item.labelRes)) },
                    iconPosition = if (horizontal) NavigationItemIconPosition.Start else NavigationItemIconPosition.Top,
                )
            }
        }
    }
}

@Composable
fun InspectorTabs(selectedIndex: Int, onSelect: (Int) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 6.dp)) {
        val scroll = maxWidth < 344.dp * LocalDensity.current.fontScale
        val strip = if (scroll) Modifier.horizontalScroll(rememberScrollState()) else Modifier
        Row(Modifier.fillMaxWidth().then(strip).selectableGroup()) {
            InspectTab.entries.forEachIndexed { index, item ->
                val weight = when (item) {
                    InspectTab.Environment -> 1.9f
                    InspectTab.Packages -> 1.5f
                    else -> 1f
                }
                val selected = index == selectedIndex
                val colors = MaterialTheme.colorScheme
                val tint by animateColorAsState(if (selected) colors.primary else colors.onSurfaceVariant)
                Column(
                    (if (scroll) Modifier.widthIn(min = 64.dp) else Modifier.weight(weight))
                        .clip(MaterialTheme.shapes.medium)
                        .selectable(selected, role = Role.Tab) { onSelect(index) }
                        .padding(horizontal = if (scroll) 8.dp else 0.dp, vertical = 4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(3.dp),
                ) {
                    val indicator by animateColorAsState(if (selected) colors.primaryContainer else Color.Transparent)
                    Box(Modifier.size(48.dp, 30.dp).background(indicator, CircleShape), contentAlignment = Alignment.Center) {
                        Icon(item.icon, null, tint = tint, modifier = Modifier.size(20.dp))
                    }
                    Text(stringResource(item.labelRes), style = MaterialTheme.typography.labelMedium, color = tint)
                }
            }
        }
    }
}

@Composable
fun WorkspaceModeTabs(filesSelected: Boolean, onSelectFiles: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().selectableGroup().padding(8.dp), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        listOf(Res.string.navigation_inspect, Res.string.navigation_files).forEachIndexed { index, label ->
            PaneTab(stringResource(label), index == 1, filesSelected == (index == 1), Modifier.weight(1f)) {
                onSelectFiles(index == 1)
            }
        }
    }
}

@Composable
internal fun PaneTab(
    label: String, end: Boolean, selected: Boolean, modifier: Modifier = Modifier,
    icon: ImageVector? = null, onClick: () -> Unit,
) {
    val color = MaterialTheme.colorScheme
    val fill by animateColorAsState(if (selected) color.primaryContainer else color.surfaceContainer)
    val tint = if (selected) color.onPrimaryContainer else color.onSurfaceVariant
    val inner by androidx.compose.animation.core.animateDpAsState(if (selected) 22.dp else 5.dp)
    val shape = androidx.compose.foundation.shape.RoundedCornerShape(
        topStart = if (end) inner else 22.dp, bottomStart = if (end) inner else 22.dp,
        topEnd = if (end) 22.dp else inner, bottomEnd = if (end) 22.dp else inner,
    )
    Row(
        modifier.heightIn(min = 48.dp).clip(shape).background(fill)
            .selectable(selected, role = Role.Tab, onClick = onClick).padding(horizontal = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, null, tint = tint, modifier = Modifier.size(18.dp))
        Text(label, color = tint, style = MaterialTheme.typography.labelLarge)
    }
}
