@file:OptIn(androidx.compose.material3.ExperimentalMaterial3ExpressiveApi::class)

package com.rstudio.mobile.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.heightIn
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
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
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
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material.icons.outlined.Save
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.ui.semantics.clearAndSetSemantics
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
    val focus = LocalFocusManager.current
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

    Column(Modifier.fillMaxSize()) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val narrow = maxWidth < 360.dp * LocalDensity.current.fontScale
            val roomForRedo = maxWidth >= 390.dp * LocalDensity.current.fontScale && editor.selection.collapsed
            Row(
                modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 2.dp, top = 6.dp, bottom = 4.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        text = if (isDirty) stringResource(Res.string.editor_dirty_file_name, fileName) else fileName,
                        modifier = Modifier.semantics { stateDescription = documentState },
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1, overflow = TextOverflow.Ellipsis,
                    )
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        val colors = MaterialTheme.colorScheme
                        val dot = when {
                            diagnostics.isNotEmpty() -> colors.error
                            isRunning -> colors.primary
                            else -> colors.tertiary
                        }
                        Box(Modifier.size(7.dp).background(dot, CircleShape))
                        val position = if (focused && !isRunning) {
                            val cursor = editor.selection.start
                            val column = cursor - editor.text.lastIndexOf('\n', cursor - 1)
                            val line = layout?.takeIf { it.layoutInput.text.text == editor.text }
                                ?.getLineForOffset(cursor)?.plus(1)
                            if (line != null) stringResource(Res.string.editor_position, line, column) else status
                        } else status
                        Text(position, style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant,
                            maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                if (showKeys) {
                    IconButton(onClick = { restore(false) }, enabled = history.canUndo, modifier = actionModifier) {
                        Icon(Icons.AutoMirrored.Rounded.Undo, stringResource(Res.string.undo_edit))
                    }
                    if (roomForRedo) {
                        IconButton(onClick = { restore(true) }, enabled = history.canRedo, modifier = actionModifier) {
                            Icon(Icons.AutoMirrored.Rounded.Redo, stringResource(Res.string.redo_edit))
                        }
                    }
                } else if (onNew != null && !narrow) {
                    IconButton(onClick = onNew, enabled = !isRunning, modifier = actionModifier) {
                        Icon(Icons.Default.Add, stringResource(Res.string.files_new_script_description))
                    }
                }
                IconButton(onClick = onSaveScript, enabled = !isRunning, modifier = actionModifier) {
                    Icon(Icons.Outlined.Save, contentDescription = stringResource(Res.string.editor_save))
                }
                FilledTonalButton(shapes = ButtonDefaults.shapes(), onClick = {
                    runTarget()
                    // A tap makes room for output. Ctrl+Enter keeps the editor focused
                    // for the next hardware command, even when an IME is visible.
                    if (showKeys) focus.clearFocus()
                }, enabled = !isRunning && target.isNotBlank(),
                    contentPadding = PaddingValues(horizontal = 10.dp), modifier = actionModifier) {
                    Icon(Icons.Rounded.PlayArrow, contentDescription = null, modifier = Modifier.size(20.dp))
                    Text(stringResource(when {
                        !editor.selection.collapsed -> Res.string.run_selection
                        target.contains('\n') -> Res.string.run_block
                        !editor.text.contains('\n') -> Res.string.editor_run
                        else -> Res.string.run_line
                    }))
                }
                Box {
                    IconButton(onClick = { menuExpanded = true }, modifier = actionModifier) {
                        Icon(Icons.Default.MoreVert, contentDescription = stringResource(Res.string.editor_more_actions))
                    }
                    DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }) {
                        if (onNew != null && (narrow || showKeys)) {
                            DropdownMenuItem(
                                text = { Text(stringResource(Res.string.files_new_script_description)) },
                                leadingIcon = { Icon(Icons.Default.Add, null) },
                                enabled = !isRunning,
                                onClick = { menuExpanded = false; onNew() },
                            )
                        }
                        if (!showKeys && history.canUndo) {
                            DropdownMenuItem(
                                text = { Text(stringResource(Res.string.undo_edit)) },
                                leadingIcon = { Icon(Icons.AutoMirrored.Rounded.Undo, null) },
                                onClick = { menuExpanded = false; restore(false) },
                            )
                        }
                        if ((!showKeys || !roomForRedo) && history.canRedo) {
                            DropdownMenuItem(
                                text = { Text(stringResource(Res.string.redo_edit)) },
                                leadingIcon = { Icon(Icons.AutoMirrored.Rounded.Redo, null) },
                                onClick = { menuExpanded = false; restore(true) },
                            )
                        }
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_run_file)) },
                            leadingIcon = { Icon(Icons.Default.PlayArrow, contentDescription = null) },
                            enabled = !isRunning,
                            onClick = { menuExpanded = false; onRunFile() },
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
                        DropdownMenuItem(
                            text = { Text(stringResource(Res.string.editor_find_replace)) },
                            leadingIcon = { Icon(Icons.Default.Search, contentDescription = null) },
                            onClick = { menuExpanded = false; searchVisible = true },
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
            Text(
                text = (1..editor.text.lineSequence().count()).joinToString("\n"),
                modifier = Modifier
                    .clearAndSetSemantics {}
                    .width(36.dp)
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
                        if (!editor.selection.collapsed || result.layoutInput.text.text != editor.text) return@drawBehind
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
        if (showKeys) {
            EditorKeys(
                onInsert = { key -> change(editor.insertRKey(key)) },
                onHide = { focus.clearFocus() },
            )
        }
    }
}
