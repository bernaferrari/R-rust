@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.rstudio.mobile.ui.icons.AutoMirroredRoundedFilledShowChart
import com.rstudio.mobile.ui.icons.RoundedCode
import com.rstudio.mobile.ui.icons.RoundedFilledFolder
import com.rstudio.mobile.ui.icons.RoundedFilledHelp
import com.rstudio.mobile.ui.icons.RoundedFilledInventory2
import com.rstudio.mobile.ui.icons.RoundedFilledLayers
import com.rstudio.mobile.ui.icons.RoundedFilledTableChart
import com.rstudio.mobile.ui.icons.RoundedFilledWidgets
import com.rstudio.mobile.ui.icons.RoundedFolder
import com.rstudio.mobile.ui.icons.RoundedHelp
import com.rstudio.mobile.ui.icons.RoundedInventory2
import com.rstudio.mobile.ui.icons.RoundedLayers
import com.rstudio.mobile.ui.icons.RoundedTableChart
import com.rstudio.mobile.ui.icons.RoundedTerminal
import com.rstudio.mobile.ui.icons.RoundedWidgets
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.StringResource
import org.jetbrains.compose.resources.stringResource

enum class Destination(
    val labelRes: StringResource,
    val icon: ImageVector,
    val selectedIcon: ImageVector = icon,
) {
    Editor(Res.string.navigation_editor, RoundedCode),
    Console(Res.string.navigation_console, RoundedTerminal),
    Inspect(Res.string.navigation_inspect, RoundedWidgets, RoundedFilledWidgets),
    Files(Res.string.navigation_files, RoundedFolder, RoundedFilledFolder),
}

enum class InspectTab(
    val labelRes: StringResource,
    val icon: ImageVector,
    val selectedIcon: ImageVector = icon,
) {
    Data(Res.string.navigation_data, RoundedTableChart, RoundedFilledTableChart),
    Plots(Res.string.navigation_plots, AutoMirroredRoundedFilledShowChart),
    Environment(Res.string.navigation_objects, RoundedLayers, RoundedFilledLayers),
    Packages(Res.string.navigation_packages, RoundedInventory2, RoundedFilledInventory2),
    Help(Res.string.navigation_help, RoundedHelp, RoundedFilledHelp),
    Files(Res.string.navigation_files, RoundedFolder, RoundedFilledFolder),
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
                    icon = { Icon(if (selected == item) item.selectedIcon else item.icon, null) },
                    label = { Text(stringResource(item.labelRes)) },
                    iconPosition = if (horizontal) NavigationItemIconPosition.Start else NavigationItemIconPosition.Top,
                )
            }
        }
    }
}

/** The companion pane already names its contents, so keep the tablet toolbar compact. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ToolWindowBar(active: InspectTab, onSelect: (InspectTab) -> Unit) {
    val colors = MaterialTheme.colorScheme
    Box(Modifier.fillMaxWidth().height(64.dp).padding(bottom = 4.dp), contentAlignment = Alignment.Center) {
        Row(
            Modifier.widthIn(max = 356.dp).fillMaxWidth().clip(CircleShape)
                .background(colors.surfaceContainerLowest).padding(horizontal = 4.dp, vertical = 2.dp)
                .selectableGroup(),
            horizontalArrangement = Arrangement.SpaceEvenly,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            InspectTab.entries.forEach { item ->
                val selected = item == active
                val label = stringResource(item.labelRes)
                val fill by animateColorAsState(if (selected) colors.primaryContainer else Color.Transparent)
                val tint by animateColorAsState(if (selected) colors.onPrimaryContainer else colors.onSurfaceVariant)
                TooltipBox(
                    positionProvider = TooltipDefaults.rememberTooltipPositionProvider(),
                    tooltip = { PlainTooltip { Text(label) } },
                    state = rememberTooltipState(),
                ) {
                    Box(
                        Modifier.size(48.dp).clip(CircleShape)
                            .selectable(selected, role = Role.Tab) { onSelect(item) },
                        contentAlignment = Alignment.Center,
                    ) {
                        Box(Modifier.size(42.dp).background(fill, CircleShape), contentAlignment = Alignment.Center) {
                            Icon(if (selected) item.selectedIcon else item.icon, label, Modifier.size(23.dp), tint)
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun InspectorTabs(active: InspectTab, onSelect: (InspectTab) -> Unit) {
    val tabs = InspectTab.entries - InspectTab.Files
    BoxWithConstraints(
        Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 4.dp),
        contentAlignment = Alignment.Center,
    ) {
        val labelStyle = if (maxWidth / tabs.size < 64.dp) MaterialTheme.typography.labelSmall
            else MaterialTheme.typography.labelMedium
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
                    Box(Modifier.size(48.dp, 30.dp).background(indicator, CircleShape), contentAlignment = Alignment.Center) {
                        Icon(if (selected) item.selectedIcon else item.icon, null, tint = tint, modifier = Modifier.size(20.dp))
                    }
                    Text(
                        label, style = labelStyle, color = tint, maxLines = 1,
                        modifier = if (spokenLabel == null) Modifier else Modifier.semantics { contentDescription = spokenLabel },
                    )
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
