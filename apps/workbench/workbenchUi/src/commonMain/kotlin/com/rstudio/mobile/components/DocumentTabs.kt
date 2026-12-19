package com.rstudio.mobile.components

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.PrimaryScrollableTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*
import com.rstudio.mobile.runtime.EditorDocument

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DocumentTabs(
    documents: List<EditorDocument>,
    activeId: String,
    onSelect: (String) -> Unit,
    onClose: (EditorDocument) -> Unit,
) {
    if (documents.isEmpty()) return
    val selected = documents.indexOfFirst { it.id == activeId }.coerceAtLeast(0)
    // The Material indicator can recompose against the previous measurement.
    // Recreate the row when its positions change in number, so a newly
    // selected tab never indexes the shorter list of old positions.
    key(documents.size) {
        PrimaryScrollableTabRow(selectedTabIndex = selected, edgePadding = 4.dp) {
            documents.forEach { document ->
                val saveState = stringResource(
                    if (document.isDirty) Res.string.document_unsaved_changes else Res.string.document_saved
                )
                Tab(
                    selected = document.id == activeId,
                    onClick = { onSelect(document.id) },
                    text = {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(document.name, maxLines = 1)
                            if (document.isDirty) {
                                Text(" •", modifier = Modifier.clearAndSetSemantics {})
                            }
                            if (documents.size > 1) {
                                IconButton(
                                    onClick = { onClose(document) },
                                    modifier = Modifier.size(48.dp),
                                ) {
                                    Icon(
                                        Icons.Default.Close,
                                        contentDescription = stringResource(Res.string.document_close, document.name),
                                    )
                                }
                            }
                        }
                    },
                    modifier = Modifier.padding(horizontal = 2.dp).semantics { stateDescription = saveState },
                )
            }
        }
    }
}
