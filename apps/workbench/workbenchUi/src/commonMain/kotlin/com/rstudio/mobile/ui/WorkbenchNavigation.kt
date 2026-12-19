@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
    Environment(Res.string.navigation_objects, Icons.Rounded.Layers),
    Packages(Res.string.navigation_packages, Icons.Rounded.Inventory2),
    Help(Res.string.navigation_help, Icons.AutoMirrored.Rounded.HelpOutline),
    Files(Res.string.navigation_files, Icons.Rounded.Folder),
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
fun InspectorTabs(active: InspectTab, includeFiles: Boolean = false, onSelect: (InspectTab) -> Unit) {
    val tabs = if (includeFiles) InspectTab.entries else InspectTab.entries - InspectTab.Files
    BoxWithConstraints(
        Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 4.dp),
        contentAlignment = Alignment.Center,
    ) {
        val labelStyle = when {
            maxWidth / tabs.size < 64.dp -> MaterialTheme.typography.labelSmall
            includeFiles && maxWidth / tabs.size >= 70.dp -> MaterialTheme.typography.labelLarge.copy(fontSize = 13.sp)
            else -> MaterialTheme.typography.labelMedium
        }
        // Size every tab to the widest label when large text requires scrolling.
        val scroll = rememberScrollState()
        val activeTab = remember { BringIntoViewRequester() }
        LaunchedEffect(active, scroll.maxValue) {
            if (scroll.maxValue in 1 until Int.MAX_VALUE) activeTab.bringIntoView()
        }
        Row(
            Modifier.horizontalScroll(scroll)
                .widthIn(min = maxWidth).width(IntrinsicSize.Max).selectableGroup(),
        ) {
            tabs.forEach { item ->
                val selected = item == active
                val colors = MaterialTheme.colorScheme
                val tint by animateColorAsState(if (selected) colors.primary else colors.onSurfaceVariant)
                val label = stringResource(item.labelRes)
                val spokenLabel = if (item == InspectTab.Environment) stringResource(Res.string.navigation_environment) else null
                Column(
                    Modifier.weight(1f).widthIn(min = 48.dp)
                        .then(if (selected) Modifier.bringIntoViewRequester(activeTab) else Modifier)
                        .clip(MaterialTheme.shapes.medium)
                        .selectable(selected, role = Role.Tab) { onSelect(item) }
                        .padding(horizontal = 3.dp, vertical = 4.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(3.dp),
                ) {
                    val indicator by animateColorAsState(if (selected) colors.primaryContainer else Color.Transparent)
                    if (!includeFiles) {
                        Box(Modifier.size(48.dp, 30.dp).background(indicator, CircleShape), contentAlignment = Alignment.Center) {
                            Icon(item.icon, null, tint = tint, modifier = Modifier.size(20.dp))
                        }
                    }
                    val background = if (includeFiles) Modifier.fillMaxWidth().heightIn(min = 40.dp)
                        .background(indicator, CircleShape) else Modifier
                    Box(background, contentAlignment = Alignment.Center) {
                        Text(
                            label, style = labelStyle, maxLines = 1,
                            color = if (selected && includeFiles) colors.onPrimaryContainer else tint,
                            modifier = if (spokenLabel == null) Modifier else Modifier.semantics { contentDescription = spokenLabel },
                        )
                    }
                }
            }
        }
    }
}

@Composable
internal fun PaneTab(
    label: String, selected: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val tint by animateColorAsState(if (selected) colors.primary else colors.onSurfaceVariant)
    val width by androidx.compose.animation.core.animateDpAsState(if (selected) 28.dp else 0.dp)
    Box(
        modifier.heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
            .selectable(selected, role = Role.Tab, onClick = onClick).padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = tint, style = MaterialTheme.typography.labelLarge)
        Box(Modifier.align(Alignment.BottomCenter).size(width, 3.dp).background(tint, CircleShape))
    }
}
