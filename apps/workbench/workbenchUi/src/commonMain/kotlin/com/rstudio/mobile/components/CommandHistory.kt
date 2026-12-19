package com.rstudio.mobile.components

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.rstudio.mobile.ui.icons.RoundedClose
import com.rstudio.mobile.ui.icons.RoundedNorthWest
import com.rstudio.workbench.resources.*
import kotlinx.coroutines.launch
import org.jetbrains.compose.resources.stringResource

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun CommandHistory(
    history: List<String>,
    draft: String?,
    onDismiss: () -> Unit,
    onRecall: (Int) -> Unit,
) {
    var query by rememberSaveable { mutableStateOf("") }
    val matches = remember(history, query) {
        history.indices.reversed().filter { history[it].contains(query.trim(), ignoreCase = true) }
    }
    val colors = MaterialTheme.colorScheme
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    fun close(index: Int? = null) {
        scope.launch {
            sheetState.hide()
            if (index == null) onDismiss() else onRecall(index)
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.surfaceContainerLow,
    ) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 16.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    stringResource(Res.string.console_history),
                    style = MaterialTheme.typography.titleLarge,
                    modifier = Modifier.weight(1f).padding(start = 8.dp).semantics { heading() },
                )
                IconButton(onClick = { close() }) {
                    Icon(RoundedClose, stringResource(Res.string.console_close_history))
                }
            }
            if (history.size > 8) {
                PaneSearch(query, stringResource(Res.string.console_search_history), Modifier.padding(top = 8.dp)) {
                    query = it
                }
            }
            LazyColumn(
                modifier = Modifier.padding(top = 12.dp).heightIn(max = 456.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                if (!draft.isNullOrEmpty() && query.isBlank()) {
                    item(key = "draft") {
                        HistoryRow(draft, first = true, last = true, label = stringResource(Res.string.console_history_draft)) {
                            close(history.size)
                        }
                        Spacer(Modifier.height(8.dp))
                    }
                }
                items(matches, key = { it }) { index ->
                    HistoryRow(history[index], first = index == matches.first(), last = index == matches.last()) {
                        close(index)
                    }
                }
                if (matches.isEmpty()) {
                    item {
                        Text(
                            stringResource(Res.string.console_history_empty),
                            color = colors.onSurfaceVariant,
                            modifier = Modifier.padding(16.dp),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun HistoryRow(
    command: String,
    first: Boolean,
    last: Boolean,
    label: String? = null,
    onClick: () -> Unit,
) {
    val top = if (first) 20.dp else 4.dp
    val bottom = if (last) 20.dp else 4.dp
    Surface(
        shape = RoundedCornerShape(top, top, bottom, bottom),
        color = MaterialTheme.colorScheme.surfaceContainerLowest,
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).clickable(onClick = onClick)
                .padding(horizontal = 16.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                if (label != null) {
                    Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                }
                Text(
                    command, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodyMedium,
                    maxLines = 3, overflow = TextOverflow.Ellipsis,
                )
            }
            Icon(RoundedNorthWest, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
