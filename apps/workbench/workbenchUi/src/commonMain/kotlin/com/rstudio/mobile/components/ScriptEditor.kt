@file:OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.components

import androidx.compose.foundation.layout.heightIn
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Info
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.clearAndSetSemantics
import com.rstudio.mobile.ui.WorkbenchTopBar
import com.rstudio.mobile.ui.ExecutionAction
import com.rstudio.mobile.ui.WorkspacePane
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.Saver
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.material.icons.filled.Add
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Undo
import androidx.compose.material.icons.automirrored.rounded.Redo
import androidx.compose.material.icons.filled.FileOpen
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.UploadFile
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material.icons.outlined.Save
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import org.jetbrains.compose.resources.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rstudio.workbench.resources.*
import com.rstudio.mobile.util.RSyntaxHighlighter
import com.rstudio.mobile.util.executionTarget
import com.rstudio.mobile.util.nextCodeLine
import com.rstudio.mobile.runtime.Diagnostic

@Composable
fun ScriptEditor(
    initialCode: String,
    fileName: String,
    isDirty: Boolean,
    isRunning: Boolean,
    status: String,
    onCodeChange: (String) -> Unit,
    onRunCode: (String) -> Unit,
    onRunFile: () -> Unit,
    onRenderPlot: () -> Unit,
    onImportCsv: () -> Unit,
    onOpenScript: () -> Unit,
    onSaveScript: () -> Unit,
    onExportScript: () -> Unit,
    diagnostics: List<Diagnostic> = emptyList(),
    onExportReport: () -> Unit = {},
    onNew: (() -> Unit)? = null,
    objects: List<String> = emptyList(),
    sessions: EditorSessions = remember { EditorSessions() },
    documentId: String = fileName,
    onStop: (() -> Unit)? = null,
    onRuntimeInfo: (() -> Unit)? = null,
    onOpenProject: (() -> Unit)? = null,
    tabs: @Composable () -> Unit = {},
) {
    // BasicTextField needs each edit back immediately, including the IME
    // composition and cursor. A collected model snapshot can lag a burst of
    // keys. Only a new document or explicit reload seeds a new buffer.
    // Only put the cursor in the Activity bundle. The runtime owns large drafts.
    val history = remember { sessions.resume(documentId, initialCode) }
    val cursorSaver = Saver<TextFieldValue, IntArray>(
        save = { intArrayOf(it.selection.start, it.selection.end) },
        restore = { TextFieldValue(initialCode, TextRange(it[0].coerceIn(0, initialCode.length), it[1].coerceIn(0, initialCode.length))) },
    )
    var editor by rememberSaveable(stateSaver = cursorSaver) {
        val first = initialCode.indexOfFirst { !it.isWhitespace() }.coerceAtLeast(0)
        val start = if (initialCode.getOrNull(first) == '#') nextCodeLine(initialCode, first) else first
        mutableStateOf(history.current ?: TextFieldValue(initialCode, TextRange(start)))
    }
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    var focused by remember { mutableStateOf(false) }
    var suggest by remember { mutableStateOf(false) }
    val suggestions = remember(suggest, editor, objects, focused) {
        if (focused && suggest) completions(editor, objects) else emptyList()
    }

    fun change(next: TextFieldValue, fromKey: Boolean = false) {
        val changed = next.text != editor.text
        suggest = fromKey && changed
        history.edit(editor, next, fromKey)
        editor = next
        if (changed) onCodeChange(next.text)
    }

    fun restore(redo: Boolean) {
        val next = history.restore(editor, redo)
        if (next == editor) return
        suggest = false
        editor = next
        onCodeChange(next.text)
    }

    val showKeys = focused && WindowInsets.ime.getBottom(LocalDensity.current) > 0
    var menuExpanded by remember { mutableStateOf(false) }
    var searchVisible by remember { mutableStateOf(false) }
    var searchQuery by remember { mutableStateOf("") }
    var replacement by remember { mutableStateOf("") }
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val lineColor = MaterialTheme.colorScheme.primary.copy(alpha = if (dark) 0.11f else 0.055f)
    val verticalScroll = rememberScrollState()
    val horizontalScroll = rememberScrollState()
    val editorLabel = stringResource(Res.string.editor_code_label)
    val documentState = stringResource(if (isDirty) Res.string.editor_unsaved_changes else Res.string.editor_saved)
    val actionModifier = Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)

    val target = remember(editor.text, editor.selection) {
        executionTarget(editor.text, editor.selection.start, editor.selection.end)
    }
    fun runTarget() {
        if (isRunning || target.isBlank()) return
        onRunCode(target)
        if (editor.selection.collapsed) {
            change(editor.copy(selection = TextRange(nextCodeLine(editor.text, editor.selection.start, target))))
        }
    }

    fun findNext() {
        if (searchQuery.isBlank()) return
        val start = editor.text.indexOf(searchQuery, editor.selection.max, ignoreCase = false)
            .let { if (it >= 0) it else editor.text.indexOf(searchQuery, ignoreCase = false) }
        if (start >= 0) change(editor.copy(selection = TextRange(start, start + searchQuery.length)))
    }

    val keyboard = LocalSoftwareKeyboardController.current
    val runWhole = !focused && editor.selection.collapsed
    val targetLabel = stringResource(when {
        !editor.selection.collapsed -> Res.string.run_selection
        target.contains('\n') -> Res.string.run_block
        !editor.text.contains('\n') -> Res.string.editor_run
        else -> Res.string.run_line
    })
    val position = if (focused && !isRunning) {
        val cursor = editor.selection.start
        val column = cursor - editor.text.lastIndexOf('\n', cursor - 1)
        val line = layout?.takeIf { it.layoutInput.text.text == editor.text }?.getLineForOffset(cursor)?.plus(1)
        if (line != null) stringResource(Res.string.editor_position, line, column) else status
    } else status
    fun execute(whole: Boolean) {
        if (isRunning) return
        if (whole) onRunFile() else runTarget()
        // Keep the caret active for stepping, including after closing the software keyboard.
        keyboard?.hide()
    }

    Column(Modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val scale = LocalDensity.current.fontScale.coerceAtLeast(1f)
            val roomForMark = maxWidth >= 338.dp * scale && (!showKeys || maxWidth >= 500.dp * scale)
            val roomForUndo = showKeys && maxWidth >= 338.dp * scale && editor.selection.collapsed
            val roomForRedo = roomForUndo && maxWidth >= 448.dp * scale
            val saveInMenu = maxWidth < 295.dp * scale || (!editor.selection.collapsed && maxWidth < 355.dp * scale)
            val description = if (runWhole) stringResource(Res.string.workbench_run_script) else targetLabel
            WorkbenchTopBar(
                fileName, isDirty, position, onRuntimeInfo.takeIf { roomForMark },
                action = if (isRunning && onStop != null) ExecutionAction.Stop(onStop) else ExecutionAction.Run(
                    label = when {
                        maxWidth < 260.dp * scale -> stringResource(Res.string.editor_run)
                        runWhole -> stringResource(Res.string.run_all)
                        else -> targetLabel
                    },
                    description = description,
                    enabled = !isRunning && (if (runWhole) editor.text else target).isNotBlank(),
                    onClick = { execute(runWhole) },
                ),
                tools = {
                    if (roomForUndo) {
                        IconButton(onClick = { restore(false) }, enabled = history.canUndo, modifier = actionModifier) {
                            Icon(Icons.AutoMirrored.Rounded.Undo, stringResource(Res.string.undo_edit))
                        }
                    }
                    if (roomForRedo) {
                        IconButton(onClick = { restore(true) }, enabled = history.canRedo, modifier = actionModifier) {
                            Icon(Icons.AutoMirrored.Rounded.Redo, stringResource(Res.string.redo_edit))
                        }
                    }
                    if (!saveInMenu) {
                        IconButton(onClick = onSaveScript, enabled = !isRunning, modifier = Modifier.size(48.dp)) {
                            Icon(Icons.Outlined.Save, stringResource(Res.string.editor_save), Modifier.size(21.dp))
                        }
                    }
                },
            ) {
                Box {
                    IconButton(onClick = { menuExpanded = true }, modifier = actionModifier) {
                        Icon(Icons.Default.MoreVert, contentDescription = stringResource(Res.string.editor_more_actions))
                    }
                    DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }) {
                        DropdownMenuItem(
                            text = { Text(if (runWhole) targetLabel else stringResource(Res.string.editor_run_file)) },
                            leadingIcon = { Icon(Icons.Default.PlayArrow, null) },
                            enabled = !isRunning && (if (runWhole) target else editor.text).isNotBlank(),
                            onClick = { menuExpanded = false; execute(!runWhole) },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_find_replace)) },
                            leadingIcon = { Icon(Icons.Default.Search, null) },
                            onClick = { menuExpanded = false; searchVisible = true },
                        )
                        if (saveInMenu) DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_save)) },
                            leadingIcon = { Icon(Icons.Outlined.Save, null) },
                            enabled = !isRunning,
                            onClick = { menuExpanded = false; onSaveScript() },
                        )
                        if (onNew != null) {
                            DropdownMenuItem(
                                text = { Text(stringResource(Res.string.files_new_script_description)) },
                                leadingIcon = { Icon(Icons.Default.Add, null) },
                                enabled = !isRunning,
                                onClick = { menuExpanded = false; onNew() },
                            )
                        }
                        if (!roomForUndo && history.canUndo) {
                            DropdownMenuItem(
                                text = { Text(stringResource(Res.string.undo_edit)) },
                                leadingIcon = { Icon(Icons.AutoMirrored.Rounded.Undo, null) },
                                onClick = { menuExpanded = false; restore(false) },
                            )
                        }
                        if (!roomForRedo && history.canRedo) {
                            DropdownMenuItem(
                                text = { Text(stringResource(Res.string.redo_edit)) },
                                leadingIcon = { Icon(Icons.AutoMirrored.Rounded.Redo, null) },
                                onClick = { menuExpanded = false; restore(true) },
                            )
                        }
                        if (onOpenProject != null) DropdownMenuItem(
                            text = { Text(stringResource(Res.string.files_open_project_description)) },
                            leadingIcon = { Icon(Icons.Outlined.FolderOpen, null) },
                            enabled = !isRunning,
                            onClick = { menuExpanded = false; onOpenProject() },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_open)) },
                            leadingIcon = { Icon(Icons.Default.UploadFile, contentDescription = null) },
                            onClick = { menuExpanded = false; onOpenScript() },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_import_data)) },
                            leadingIcon = { Icon(Icons.Default.FileOpen, contentDescription = null) },
                            onClick = { menuExpanded = false; onImportCsv() },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_export)) },
                            leadingIcon = { Icon(Icons.Outlined.Save, contentDescription = null) },
                            onClick = { menuExpanded = false; onExportScript() },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_render_plot)) },
                            leadingIcon = { Icon(Icons.Default.Image, contentDescription = null) },
                            enabled = !isRunning,
                            onClick = { menuExpanded = false; onRenderPlot() },
                        )
                        if (!roomForMark && onRuntimeInfo != null) DropdownMenuItem(
                            text = { Text(stringResource(Res.string.workbench_runtime_information)) },
                            leadingIcon = { Icon(Icons.Outlined.Info, null) },
                            onClick = { menuExpanded = false; onRuntimeInfo() },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_export_report)) },
                            leadingIcon = { Icon(Icons.Default.FileOpen, contentDescription = null) },
                            onClick = { menuExpanded = false; onExportReport() },
                        )
                    }
                }
            }
        }

        tabs()
        WorkspacePane(Modifier.weight(1f).fillMaxWidth()) {
            Column(Modifier.fillMaxSize()) {
                if (searchVisible) {
                    Column(Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            OutlinedTextField(
                                value = searchQuery,
                                onValueChange = { searchQuery = it },
                                modifier = Modifier.weight(1f),
                                label = { Text(stringResource(Res.string.editor_find)) },
                                singleLine = true,
                            )
                            OutlinedTextField(
                                value = replacement,
                                onValueChange = { replacement = it },
                                modifier = Modifier.weight(1f),
                                label = { Text(stringResource(Res.string.editor_replace_with)) },
                                singleLine = true,
                            )
                        }
                        Row(
                            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            TextButton(onClick = ::findNext, modifier = actionModifier) { Text(stringResource(Res.string.editor_find_next)) }
                            TextButton(onClick = {
                                if (searchQuery.isNotEmpty()) {
                                    val replaced = editor.text.replace(searchQuery, replacement, ignoreCase = false)
                                    change(TextFieldValue(replaced, TextRange(replaced.length)))
                                }
                            }, modifier = actionModifier) { Text(stringResource(Res.string.editor_replace_all)) }
                            TextButton(onClick = { searchVisible = false }, modifier = actionModifier) { Text(stringResource(Res.string.editor_close_search)) }
                        }
                    }
                }

                if (diagnostics.isNotEmpty()) {
                    Column(Modifier.fillMaxWidth().heightIn(max = 72.dp).verticalScroll(rememberScrollState()).padding(horizontal = 10.dp, vertical = 2.dp)) {
                        diagnostics.forEach { diagnostic ->
                            Text(
                                text = diagnostic.line?.let { line ->
                                    stringResource(Res.string.editor_diagnostic_line, line, diagnostic.message)
                                } ?: diagnostic.message,
                                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                                color = MaterialTheme.colorScheme.error,
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }

                Row(
                    Modifier
                        .weight(1f).fillMaxWidth()
                        .onPreviewKeyEvent { event ->
                            if (event.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                            if (event.key == Key.Tab && !event.isShiftPressed && !event.isCtrlPressed && suggestions.isNotEmpty()) {
                                change(suggestions.first().insert(editor))
                                return@onPreviewKeyEvent true
                            }
                            if (!event.isCtrlPressed) return@onPreviewKeyEvent false
                            when {
                                event.key == Key.Z -> { restore(event.isShiftPressed); true }
                                event.key == Key.Y -> { restore(true); true }
                                event.key == Key.F -> { searchVisible = true; true }
                                event.key == Key.S -> { if (!isRunning) onSaveScript(); true }
                                event.key == Key.Enter && event.isShiftPressed -> { if (!isRunning) onRunFile(); true }
                                event.key == Key.Enter -> { runTarget(); true }
                                else -> false
                            }
                        },
                ) {
                    val count = remember(editor.text) { editor.text.count { it == '\n' } + 1 }
                    val numbers = remember(count) { (1..count).joinToString("\n") }
                    val digits = count.toString().length.coerceAtLeast(2)
                    val numberWidth = with(LocalDensity.current) { (digits * 8).sp.toDp() }
                    Text(
                        text = numbers,
                        modifier = Modifier
                            .clearAndSetSemantics {}
                            .width(20.dp + numberWidth)
                            .fillMaxHeight()
                            .verticalScroll(verticalScroll, enabled = false)
                            .padding(horizontal = 6.dp, vertical = 10.dp),
                        style = MaterialTheme.typography.bodySmall.copy(
                            fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                            fontSize = 13.sp,
                            textAlign = TextAlign.End,
                            lineHeight = 23.sp,
                        ),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    BasicTextField(
                        value = editor,
                        onValueChange = { change(indentNewLine(editor, it), fromKey = true) },
                        onTextLayout = { layout = it },
                        modifier = Modifier
                            .fillMaxSize()
                            .drawBehind {
                                val result = layout ?: return@drawBehind
                                if (!focused || !editor.selection.collapsed || result.layoutInput.text.text != editor.text) return@drawBehind
                                val line = result.getLineForOffset(editor.selection.start)
                                val top = result.getLineTop(line)
                                drawRect(
                                    lineColor, Offset(0f, top + 10.dp.toPx() - verticalScroll.value),
                                    Size(size.width, result.getLineBottom(line) - top),
                                )
                            }
                            .verticalScroll(verticalScroll)
                            .horizontalScroll(horizontalScroll)
                            .padding(horizontal = 6.dp, vertical = 10.dp)
                            .onFocusChanged { focused = it.hasFocus }
                            .semantics { contentDescription = editorLabel; stateDescription = documentState },
                        textStyle = MaterialTheme.typography.bodyMedium.copy(
                            color = MaterialTheme.colorScheme.onSurface,
                            fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                            fontSize = 15.sp,
                            lineHeight = 23.sp,
                        ),
                        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                        visualTransformation = remember(dark) {
                            VisualTransformation { text ->
                                TransformedText(RSyntaxHighlighter.highlight(text, dark), OffsetMapping.Identity)
                            }
                        },
                    )
                }

                if (suggestions.isNotEmpty()) {
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 6.dp)) {
                        for (item in suggestions) {
                            TextButton(onClick = { change(item.insert(editor)) }, modifier = actionModifier) {
                                Text(if (item.function) "${item.name}()" else item.name,
                                    fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace)
                            }
                        }
                    }
                }
            }
        }
        if (showKeys) {
            EditorKeys(
                onInsert = { key -> change(editor.insertRKey(key)) },
                onHide = { keyboard?.hide() },
            )
        }
    }
}
