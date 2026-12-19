@file:OptIn(ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.sp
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
            .heightIn(min = 68.dp).padding(start = 10.dp, end = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val info = stringResource(Res.string.workbench_runtime_information)
        IconButton(onClick = onRuntimeInfo, modifier = Modifier.size(48.dp).semantics { contentDescription = info }) {
            Box(Modifier.size(42.dp).background(colors.primary, MaterialShapes.Cookie9Sided.toShape())
                .clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
                Text("R", color = colors.onPrimary, fontSize = 23.sp, style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold)
            }
        }
        Column(Modifier.weight(1f).padding(start = 8.dp)) {
            Text(
                projectName ?: stringResource(Res.string.workbench_title),
                style = MaterialTheme.typography.titleLarge, fontSize = 21.sp,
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
        Spacer(Modifier.width(6.dp))
        Button(
            onClick = if (isRunning) onStop else onRun,
            shapes = ButtonDefaults.shapes(pressedShape = RoundedCornerShape(12.dp)),
            colors = ButtonDefaults.buttonColors(containerColor = if (isRunning) colors.error else colors.primary,
                contentColor = if (isRunning) colors.onError else colors.onPrimary),
            contentPadding = PaddingValues(start = 13.dp, end = 18.dp),
            modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = action },
        ) {
            Icon(if (isRunning) Icons.Default.Stop else Icons.Rounded.PlayArrow, null, Modifier.size(22.dp))
            Spacer(Modifier.width(4.dp))
            Text(stringResource(if (isRunning) Res.string.console_stop else Res.string.run_all), maxLines = 1)
        }
    }
}
