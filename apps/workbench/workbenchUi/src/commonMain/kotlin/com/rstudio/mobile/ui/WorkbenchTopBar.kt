package com.rstudio.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.rstudio.workbench.resources.*

@Composable
fun WorkbenchTopBar(
    projectName: String?,
    fileName: String,
    isDirty: Boolean,
    isRunning: Boolean,
    onOpenProject: () -> Unit,
    onRuntimeInfo: () -> Unit,
    onStop: () -> Unit,
    onRun: () -> Unit,
    showFile: Boolean = true,
) {
    val colors = MaterialTheme.colorScheme
    val saveState = stringResource(if (isDirty) Res.string.document_unsaved_changes else Res.string.document_saved)
    val action = stringResource(if (isRunning) Res.string.workbench_stop_execution else Res.string.workbench_run_script)
    Row(
        Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.statusBars.union(WindowInsets.displayCutout))
            .heightIn(min = 60.dp).padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(34.dp).background(colors.primary, RoundedCornerShape(10.dp)).clearAndSetSemantics {},
            contentAlignment = Alignment.Center,
        ) {
            Text("R", color = colors.onPrimary, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.ExtraBold)
        }
        Column(Modifier.weight(1f).padding(start = 10.dp)) {
            Text(
                projectName ?: stringResource(Res.string.workbench_title),
                style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (showFile) {
                Text(
                    fileName, style = MaterialTheme.typography.labelMedium,
                    color = colors.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.semantics { stateDescription = saveState },
                )
            }
        }
        IconButton(onClick = onOpenProject, enabled = !isRunning, modifier = Modifier.size(48.dp)) {
            Icon(Icons.Outlined.FolderOpen, contentDescription = stringResource(Res.string.files_open_project_description))
        }
        IconButton(onClick = onRuntimeInfo, modifier = Modifier.size(48.dp)) {
            Icon(Icons.Outlined.Info, contentDescription = stringResource(Res.string.workbench_runtime_information))
        }
        Button(
            onClick = if (isRunning) onStop else onRun,
            shape = RoundedCornerShape(12.dp),
            colors = ButtonDefaults.buttonColors(containerColor = if (isRunning) colors.error else colors.primary,
                contentColor = if (isRunning) colors.onError else colors.onPrimary),
            contentPadding = PaddingValues(start = 8.dp, end = 14.dp),
            modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = action },
        ) {
            Icon(if (isRunning) Icons.Default.Stop else Icons.Default.PlayArrow, null, Modifier.size(20.dp))
            Spacer(Modifier.width(4.dp))
            Text(stringResource(if (isRunning) Res.string.console_stop else Res.string.run_all), maxLines = 1)
        }
    }
}
