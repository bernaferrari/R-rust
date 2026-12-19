package com.rstudio.mobile.components

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.rstudio.mobile.ui.icons.AutoMirroredRoundedFilledOpenInNew
import com.rstudio.mobile.ui.icons.RoundedClose
import com.rstudio.mobile.ui.icons.RoundedDelete
import com.rstudio.mobile.ui.icons.RoundedMoreVert
import com.rstudio.mobile.ui.icons.RoundedRefresh
import com.rstudio.mobile.ui.icons.RoundedSearch
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.stringResource

@Composable
fun PaneSearch(value: String, label: String, modifier: Modifier = Modifier, onChange: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    TextField(
        value, onChange, modifier.fillMaxWidth(), singleLine = true, shape = CircleShape,
        label = { Text(label) },
        leadingIcon = { Icon(RoundedSearch, null) },
        trailingIcon = if (value.isEmpty()) null else ({
            IconButton(onClick = { onChange("") }) { Icon(RoundedClose, stringResource(Res.string.clear_search)) }
        }),
        colors = TextFieldDefaults.colors(
            focusedContainerColor = colors.surfaceContainer, unfocusedContainerColor = colors.surfaceContainer,
            focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
        ),
    )
}

@Composable
internal fun RowScope.FileAction(
    label: String, description: String, icon: ImageVector, onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = onClick, modifier = Modifier.weight(1f).semantics { contentDescription = description },
        shape = MaterialTheme.shapes.medium,
        color = colors.surfaceContainerLow,
        contentColor = colors.onSurface,
    ) {
        Column(Modifier.fillMaxWidth().heightIn(min = 76.dp).padding(8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically)) {
            Icon(icon, null, tint = colors.onSurfaceVariant)
            Text(label, style = MaterialTheme.typography.labelLarge)
        }
    }
}

/** Secondary row actions live here so tapping anywhere else stays non-destructive. */
@Composable
fun RowActions(
    name: String,
    removeDescription: String,
    onRemove: () -> Unit,
    onOpen: (() -> Unit)? = null,
) {
    var expanded by remember(name) { mutableStateOf(false) }
    Box {
        IconButton(onClick = { expanded = true }, modifier = Modifier.size(48.dp)) {
            Icon(RoundedMoreVert, stringResource(Res.string.row_actions, name),
                Modifier.size(20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            if (onOpen != null) {
                DropdownMenuItem(
                    text = { Text(stringResource(Res.string.environment_open)) },
                    leadingIcon = { Icon(AutoMirroredRoundedFilledOpenInNew, null) },
                    onClick = { expanded = false; onOpen() },
                )
            }
            DropdownMenuItem(
                text = { Text(stringResource(Res.string.row_remove)) },
                leadingIcon = { Icon(RoundedDelete, null) },
                modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = removeDescription },
                onClick = { expanded = false; onRemove() },
            )
        }
    }
}

@Composable
fun RefreshPaneButton(label: String, onRefresh: () -> Unit) {
    IconButton(onClick = onRefresh, modifier = Modifier.size(48.dp)) {
        Icon(RoundedRefresh, label, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun PaneAction(label: String, icon: ImageVector, enabled: Boolean = true, onClick: () -> Unit) {
    TextButton(onClick = onClick, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp)) {
        Icon(icon, null, Modifier.size(18.dp))
        Spacer(Modifier.width(6.dp))
        Text(label)
    }
}
