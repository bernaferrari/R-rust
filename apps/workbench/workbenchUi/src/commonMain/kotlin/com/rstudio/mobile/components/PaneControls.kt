package com.rstudio.mobile.components

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.stringResource

@Composable
fun PaneSearch(value: String, label: String, modifier: Modifier = Modifier, onChange: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    TextField(
        value, onChange, modifier.fillMaxWidth(), singleLine = true, shape = CircleShape,
        label = { Text(label) },
        leadingIcon = { Icon(Icons.Rounded.Search, null) },
        trailingIcon = if (value.isEmpty()) null else ({
            IconButton(onClick = { onChange("") }) { Icon(Icons.Rounded.Close, stringResource(Res.string.clear_search)) }
        }),
        colors = TextFieldDefaults.colors(
            focusedContainerColor = colors.surfaceContainer, unfocusedContainerColor = colors.surfaceContainer,
            focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
        ),
    )
}

@Composable
internal fun RowScope.FileAction(
    label: String, description: String, icon: ImageVector, onClick: () -> Unit, primary: Boolean = false,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = onClick, modifier = Modifier.weight(1f).semantics { contentDescription = description },
        shape = MaterialTheme.shapes.medium,
        color = if (primary) colors.primaryContainer else colors.surfaceContainer,
        contentColor = if (primary) colors.onPrimaryContainer else colors.onSurface,
    ) {
        Column(Modifier.fillMaxWidth().heightIn(min = 84.dp).padding(8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically)) {
            Icon(icon, null)
            Text(label, style = MaterialTheme.typography.labelLarge)
        }
    }
}
