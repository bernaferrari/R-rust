@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.stringResource

internal sealed class ExecutionAction(val onClick: () -> Unit) {
    class Run(val label: String, val description: String, val enabled: Boolean, onClick: () -> Unit) : ExecutionAction(onClick)
    class Stop(onClick: () -> Unit) : ExecutionAction(onClick)
}

/** The active document owns the title and the only prominent action. */
@Composable
internal fun WorkbenchTopBar(
    fileName: String,
    isDirty: Boolean,
    subtitle: String,
    onRuntimeInfo: (() -> Unit)?,
    action: ExecutionAction,
    tools: @Composable RowScope.() -> Unit = {},
    menu: @Composable () -> Unit = {},
) {
    val colors = MaterialTheme.colorScheme
    val saveState = stringResource(if (isDirty) Res.string.document_unsaved_changes else Res.string.document_saved)
    val stopping = action is ExecutionAction.Stop
    val description = when (action) {
        is ExecutionAction.Stop -> stringResource(Res.string.workbench_stop_execution)
        is ExecutionAction.Run -> action.description
    }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onRuntimeInfo != null) {
            val info = stringResource(Res.string.workbench_runtime_information)
            IconButton(onClick = onRuntimeInfo, modifier = Modifier.size(48.dp).semantics { contentDescription = info }) {
                Box(Modifier.size(34.dp).background(colors.primaryContainer, MaterialShapes.Cookie9Sided.toShape())
                    .clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
                    Text("R", color = colors.onPrimaryContainer, fontSize = 19.sp, style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.Bold)
                }
            }
        }
        Column(Modifier.weight(1f).padding(horizontal = 6.dp)) {
            Text(
                if (isDirty) stringResource(Res.string.editor_dirty_file_name, fileName) else fileName,
                modifier = Modifier.semantics { stateDescription = saveState },
                style = MaterialTheme.typography.titleMedium, fontSize = 18.sp,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Text(subtitle, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        tools()
        Spacer(Modifier.width(4.dp))
        Button(
            onClick = action.onClick,
            enabled = action !is ExecutionAction.Run || action.enabled,
            shapes = ButtonDefaults.shapes(pressedShape = RoundedCornerShape(12.dp)),
            colors = ButtonDefaults.buttonColors(containerColor = if (stopping) colors.error else colors.primary,
                contentColor = if (stopping) colors.onError else colors.onPrimary),
            contentPadding = PaddingValues(start = 10.dp, end = 15.dp),
            modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = description },
        ) {
            Icon(if (stopping) Icons.Default.Stop else Icons.Rounded.PlayArrow, null, Modifier.size(20.dp))
            Spacer(Modifier.width(3.dp))
            Text(when (action) {
                is ExecutionAction.Stop -> stringResource(Res.string.console_stop)
                is ExecutionAction.Run -> action.label
            }, maxLines = 1)
        }
        menu()
    }
}

@Composable
fun RunningSessionBar(fileName: String, isDirty: Boolean, status: String, onStop: () -> Unit) {
    WorkbenchTopBar(
        fileName = fileName, isDirty = isDirty, subtitle = status, onRuntimeInfo = null,
        action = ExecutionAction.Stop(onStop),
    )
}
