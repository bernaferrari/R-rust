package com.rstudio.mobile.ui

import org.jetbrains.compose.resources.StringResource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Help
import androidx.compose.material.icons.automirrored.filled.ListAlt
import androidx.compose.material.icons.filled.Code
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.InsertChart
import androidx.compose.material.icons.filled.TableRows
import androidx.compose.material.icons.filled.Terminal
import androidx.compose.material.icons.filled.Widgets
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.vector.ImageVector
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*

enum class Destination(val labelRes: StringResource, val icon: ImageVector) {
    Editor(Res.string.navigation_editor, Icons.Default.Code),
    Console(Res.string.navigation_console, Icons.Default.Terminal),
    Inspect(Res.string.navigation_inspect, Icons.Default.Widgets),
    Files(Res.string.navigation_files, Icons.Default.Folder),
}

enum class InspectTab(val labelRes: StringResource, val icon: ImageVector) {
    Data(Res.string.navigation_data, Icons.Default.TableRows),
    Plots(Res.string.navigation_plots, Icons.Default.InsertChart),
    Environment(Res.string.navigation_environment, Icons.AutoMirrored.Filled.ListAlt),
    Packages(Res.string.navigation_packages, Icons.Default.Widgets),
    Help(Res.string.navigation_help, Icons.AutoMirrored.Filled.Help),
}

@Composable
fun WorkbenchNavigationBar(selected: Destination, onSelect: (Destination) -> Unit) {
    NavigationBar {
        Destination.entries.forEach { item ->
            NavigationBarItem(
                selected = selected == item,
                onClick = { onSelect(item) },
                icon = { Icon(item.icon, contentDescription = null) },
                label = { Text(stringResource(item.labelRes)) },
            )
        }
    }
}

@Composable
fun InspectorTabs(selectedIndex: Int, onSelect: (Int) -> Unit) {
    val colors = MaterialTheme.colorScheme
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        // Reserve more room for Environment and Packages. At large font
        // scales keep the labels intact and let the tab strip scroll.
        if (maxWidth >= 350.dp * LocalDensity.current.fontScale) {
            Row(Modifier.fillMaxWidth().selectableGroup()) {
                InspectTab.entries.forEachIndexed { index, item ->
                    val selected = selectedIndex == index
                    val space = when (item) {
                        InspectTab.Environment -> 1.85f
                        InspectTab.Packages -> 1.45f
                        else -> 1f
                    }
                    Tab(
                        selected = selected,
                        onClick = { onSelect(index) },
                        selectedContentColor = colors.primary,
                        unselectedContentColor = colors.onSurfaceVariant,
                        modifier = Modifier.weight(space).heightIn(min = 64.dp).drawBehind {
                            if (selected) drawLine(
                                colors.primary, Offset(0f, size.height), Offset(size.width, size.height),
                                strokeWidth = 5.dp.toPx(),
                            )
                        },
                    ) {
                        Icon(item.icon, null, Modifier.size(20.dp))
                        Spacer(Modifier.height(4.dp))
                        Text(stringResource(item.labelRes), style = MaterialTheme.typography.labelMedium)
                    }
                }
            }
        } else {
            ScrollableTabRow(selectedTabIndex = selectedIndex, edgePadding = 8.dp) {
                InspectTab.entries.forEachIndexed { index, item ->
                    Tab(
                        selected = selectedIndex == index,
                        onClick = { onSelect(index) },
                        icon = { Icon(item.icon, null) },
                        text = { Text(stringResource(item.labelRes)) },
                        unselectedContentColor = colors.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
fun WorkspaceModeTabs(filesSelected: Boolean, onSelectFiles: (Boolean) -> Unit) {
    ScrollableTabRow(selectedTabIndex = if (filesSelected) 1 else 0, edgePadding = 8.dp) {
        Tab(selected = !filesSelected, onClick = { onSelectFiles(false) }, text = { Text(stringResource(Res.string.navigation_inspect)) })
        Tab(selected = filesSelected, onClick = { onSelectFiles(true) }, text = { Text(stringResource(Res.string.navigation_files)) })
    }
}
