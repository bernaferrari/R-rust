package com.rstudio.mobile.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.FileDownload
import androidx.compose.material.icons.filled.TableRows
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.ArrowDownward
import androidx.compose.foundation.layout.size
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import org.jetbrains.compose.resources.pluralStringResource
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*
import com.rstudio.mobile.runtime.DataTable

@Composable
fun DataTableView(table: DataTable?, onExport: () -> Unit = {}, onLoadMore: () -> Unit = {}) {
    if (table == null) {
        Column(
            modifier = Modifier.fillMaxSize().padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Icon(Icons.Default.TableRows, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            Text(stringResource(Res.string.table_empty_title), style = MaterialTheme.typography.titleLarge)
            Text(
                stringResource(Res.string.table_empty_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        return
    }

    val horizontal = rememberScrollState()
    var query by remember(table.title) { mutableStateOf("") }
    var sortColumn by remember(table.title) { mutableIntStateOf(-1) }
    var ascending by remember(table.title) { mutableStateOf(true) }
    val visibleRows = remember(table, query, sortColumn, ascending) {
        val filtered = table.rows.withIndex().filter { (_, row) -> query.isBlank() || row.any { it.contains(query, ignoreCase = true) } }
        if (sortColumn !in table.columns.indices) filtered else filtered.sortedWith { left, right ->
            val comparison = compareCells(left.value.getOrElse(sortColumn) { "" }, right.value.getOrElse(sortColumn) { "" })
            if (ascending) comparison else -comparison
        }
    }
    Column(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxWidth().padding(12.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(table.title, style = MaterialTheme.typography.titleLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    val shown = table.rows.size
                    Text(
                        if (shown < table.totalRows) {
                            pluralStringResource(Res.plurals.table_loaded_rows, table.totalRows, shown, table.totalRows)
                        } else {
                            pluralStringResource(Res.plurals.table_total_rows, table.totalRows, table.totalRows)
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                PaneAction(stringResource(Res.string.table_export_csv), Icons.Rounded.FileDownload, onClick = onExport)
            }
            PaneSearch(query, stringResource(Res.string.table_filter_label), Modifier.fillMaxWidth().padding(top = 8.dp)) { query = it }
        }
        HorizontalDivider()
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val minimum = if (table.columns.size == 2) 112.dp else 144.dp
            val cellWidth = maxOf(minimum, (maxWidth - 72.dp) / table.columns.size.coerceAtLeast(1))
            Column(Modifier.fillMaxSize().horizontalScroll(horizontal)) {
                TableRow(
                    cells = listOf(stringResource(Res.string.table_row_number_marker)) + table.columns,
                    cellWidth = cellWidth,
                    header = true,
                    sortColumn = sortColumn,
                    ascending = ascending,
                    onCellClick = { index ->
                        val column = index - 1
                        if (column == sortColumn) ascending = !ascending else { sortColumn = column; ascending = true }
                    },
                )
                HorizontalDivider()
                LazyColumn(Modifier.fillMaxSize()) {
                    if (visibleRows.isEmpty() && query.isNotBlank()) {
                        item {
                            Text(stringResource(Res.string.table_no_matches),
                                modifier = Modifier.padding(16.dp), style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    items(visibleRows, key = { it.index }) { (index, row) ->
                        TableRow(cells = listOf((table.rowOffset + index + 1).toString()) + row, cellWidth = cellWidth, header = false, onCellClick = {})
                        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = .5f))
                    }
                    if (table.rowOffset + table.rows.size < table.totalRows) {
                        item {
                            androidx.compose.material3.TextButton(onClick = onLoadMore, modifier = Modifier.fillMaxWidth()) {
                                Text(stringResource(Res.string.table_load_more))
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TableRow(
    cells: List<String>,
    cellWidth: Dp,
    header: Boolean,
    sortColumn: Int = -1,
    ascending: Boolean = true,
    onCellClick: (Int) -> Unit,
) {
    Row(
        modifier = Modifier
            .background(if (header) MaterialTheme.colorScheme.surfaceContainer else MaterialTheme.colorScheme.surfaceContainerLowest)
            .padding(horizontal = 8.dp, vertical = if (header) 2.dp else 10.dp),
    ) {
        cells.forEachIndexed { index, cell ->
            var cellModifier = Modifier.width(if (index == 0) 56.dp else cellWidth).padding(end = 10.dp)
            if (header) {
                if (index > 0) {
                    val selected = sortColumn == index - 1
                    val description = stringResource(Res.string.table_sort_column, cell)
                    val state = stringResource(
                        when {
                            !selected -> Res.string.table_sort_state_none
                            ascending -> Res.string.table_sort_state_ascending
                            else -> Res.string.table_sort_state_descending
                        }
                    )
                    val action = stringResource(
                        if (selected && ascending) Res.string.table_sort_action_descending
                        else Res.string.table_sort_action_ascending,
                        cell,
                    )
                    cellModifier = cellModifier
                        .clickable(onClickLabel = action, role = Role.Button) { onCellClick(index) }
                        .semantics {
                            contentDescription = description
                            stateDescription = state
                        }
                } else {
                    val description = stringResource(Res.string.table_row_number_header)
                    cellModifier = cellModifier.semantics { contentDescription = description }
                }
                cellModifier = cellModifier.heightIn(min = 48.dp).wrapContentHeight(Alignment.CenterVertically)
            }
            Row(cellModifier, verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = cell,
                    color = if (index == 0) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium.copy(
                        fontFamily = if (header) MaterialTheme.typography.labelLarge.fontFamily else FontFamily.Monospace,
                        fontWeight = if (header) FontWeight.SemiBold else FontWeight.Normal,
                    ),
                )
                if (header && index > 0 && index - 1 == sortColumn) {
                    Icon(
                        if (ascending) Icons.Default.ArrowUpward else Icons.Default.ArrowDownward,
                        contentDescription = null, modifier = Modifier.size(16.dp),
                        tint = MaterialTheme.colorScheme.primary,
                    )
                }
            }
        }
    }
}

private fun compareCells(left: String, right: String): Int {
    val leftNumber = left.toDoubleOrNull()
    val rightNumber = right.toDoubleOrNull()
    return when {
        leftNumber != null && rightNumber != null -> leftNumber.compareTo(rightNumber)
        leftNumber != null -> -1
        rightNumber != null -> 1
        else -> left.compareTo(right, ignoreCase = true)
    }
}
