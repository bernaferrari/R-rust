package com.rstudio.mobile.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.rstudio.mobile.runtime.EnvEntry
import com.rstudio.mobile.ui.icons.RoundedAbc
import com.rstudio.mobile.ui.icons.RoundedDataArray
import com.rstudio.mobile.ui.icons.RoundedDataObject
import com.rstudio.mobile.ui.icons.RoundedFunctions
import com.rstudio.mobile.ui.icons.RoundedNumbers
import com.rstudio.mobile.ui.icons.RoundedTableChart
import com.rstudio.mobile.ui.icons.RoundedToggleOn
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.pluralStringResource
import org.jetbrains.compose.resources.stringResource

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun EnvironmentBrowser(
    entries: List<EnvEntry>,
    onRefresh: () -> Unit,
    onOpen: (String) -> Unit,
    onRemove: (String) -> Unit,
) {
    var query by rememberSaveable { mutableStateOf("") }
    val filtered = remember(entries, query) {
        entries.filter { query.isBlank() || it.name.contains(query, true) || it.kind.contains(query, true) }
    }
    Column(Modifier.fillMaxSize().padding(12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Column {
                Text(stringResource(Res.string.environment_title), style = MaterialTheme.typography.titleLarge)
                Text(
                    pluralStringResource(Res.plurals.environment_object_count, entries.size, entries.size),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            RefreshPaneButton(stringResource(Res.string.environment_refresh), onRefresh)
        }
        PaneSearch(query, stringResource(Res.string.environment_search_label), Modifier.fillMaxWidth()) { query = it }
        if (filtered.isEmpty()) {
            Text(
                stringResource(if (entries.isEmpty()) Res.string.environment_empty else Res.string.environment_no_matches),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        } else {
            LazyColumn(Modifier.fillMaxSize()) {
                items(filtered, key = { it.name }) { entry ->
                    val openLabel = stringResource(Res.string.environment_open_object, entry.name)
                    val removeLabel = stringResource(Res.string.environment_remove_object, entry.name)
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 68.dp)
                            .clickable(onClickLabel = openLabel, role = Role.Button) { onOpen(entry.name) }
                            .semantics { contentDescription = openLabel }
                            .padding(start = 4.dp, top = 10.dp, bottom = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ObjectTypeIcon(entry.kind)
                        Column(Modifier.weight(1f).padding(start = 12.dp), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                Text(entry.name, modifier = Modifier.alignByBaseline(), style = MaterialTheme.typography.titleSmall,
                                    maxLines = 2, overflow = TextOverflow.Ellipsis)
                                Text(entry.kind, modifier = Modifier.alignByBaseline(), style = MaterialTheme.typography.labelMedium,
                                    color = MaterialTheme.colorScheme.tertiary)
                            }
                            Text(entry.summary, style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2,
                                overflow = TextOverflow.Ellipsis)
                        }
                        RowActions(
                            name = entry.name,
                            removeDescription = removeLabel,
                            onRemove = { onRemove(entry.name) },
                            onOpen = { onOpen(entry.name) },
                        )
                    }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = .5f))
                }
            }
        }
    }
}

@Composable
private fun ObjectTypeIcon(kind: String) {
    val colors = MaterialTheme.colorScheme
    val icon = when (kind.substringBefore(' ')) {
        "data.frame", "matrix" -> RoundedTableChart
        "integer", "real", "numeric", "double" -> RoundedNumbers
        "string", "character" -> RoundedAbc
        "logical" -> RoundedToggleOn
        "function", "closure" -> RoundedFunctions
        "list" -> RoundedDataObject
        else -> RoundedDataArray
    }
    val tint = when (icon) {
        RoundedTableChart -> colors.tertiary
        RoundedAbc -> colors.secondary
        else -> colors.primary
    }
    Box(
        Modifier.size(36.dp).background(tint.copy(alpha = .1f), RoundedCornerShape(12.dp)),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, null, tint = tint, modifier = Modifier.size(21.dp))
    }
}
