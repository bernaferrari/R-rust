package com.rstudio.mobile.components

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.rstudio.mobile.ui.icons.RoundedArrowUpward
import com.rstudio.mobile.ui.icons.RoundedChevronRight
import com.rstudio.mobile.ui.icons.RoundedCleaningServices
import com.rstudio.mobile.ui.icons.RoundedHistory
import com.rstudio.mobile.util.AnsiPalette
import com.rstudio.mobile.util.AnsiParser
import com.rstudio.workbench.resources.*
import org.jetbrains.compose.resources.stringResource

/** Shared by the full-screen console and the console below the tablet editor. */
class ConsoleInputState internal constructor(
    internal val input: MutableState<TextFieldValue>,
    internal val draft: MutableState<TextFieldValue>,
    internal val index: MutableIntState,
)

@Composable
fun rememberConsoleInputState(history: List<String>): ConsoleInputState {
    val input = rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue()) }
    val draft = rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue()) }
    val index = rememberSaveable(history) { mutableIntStateOf(history.size) }
    return remember(input, draft, index) { ConsoleInputState(input, draft, index) }
}

@Composable
fun ConsoleView(
    console: String,
    history: List<String>,
    lastValueSummary: String?,
    errorMessage: String?,
    isRunning: Boolean,
    status: String,
    onEvaluate: (String) -> Unit,
    onClear: () -> Unit,
    onCancel: () -> Unit,
    embedded: Boolean = false,
    inputFocus: FocusRequester = remember { FocusRequester() },
    inputState: ConsoleInputState = rememberConsoleInputState(history),
) {
    val isDarkConsole = MaterialTheme.colorScheme.background.luminance() < 0.5f
    val ansiPalette = if (isDarkConsole) AnsiPalette.dark else AnsiPalette.light
    val consoleLines = remember(console, ansiPalette) { AnsiParser.parseLines(console, ansiPalette) }
    val listState = rememberLazyListState()
    val horizontal = rememberScrollState()
    var input by inputState.input
    var historyIndex by inputState.index
    var draft by inputState.draft
    var historyOpen by rememberSaveable(history, isRunning) { mutableStateOf(false) }
    val keyboard = LocalSoftwareKeyboardController.current
    val actionModifier = Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
    val outputLabel = stringResource(Res.string.console_output)
    val historyPosition = if (historyIndex == history.size) {
        stringResource(Res.string.console_history_draft)
    } else {
        stringResource(Res.string.console_history_position, historyIndex + 1, history.size)
    }

    fun recall(index: Int) {
        if (isRunning || index !in 0..history.size) return
        if (historyIndex == history.size) draft = input
        historyIndex = index
        input = if (index == history.size) draft else {
            val code = history[index]
            TextFieldValue(code, selection = TextRange(code.length))
        }
    }

    if (historyOpen && !isRunning && history.isNotEmpty()) {
        CommandHistory(
            history = history,
            draft = draft.text.takeIf { historyIndex < history.size },
            onDismiss = { historyOpen = false },
            onRecall = {
                recall(it)
                historyOpen = false
                inputFocus.requestFocus()
                keyboard?.show()
            },
        )
    }

    fun submit() {
        val command = input.text.trim()
        if (command.isNotEmpty() && !isRunning) {
            onEvaluate(command)
            input = TextFieldValue()
            draft = TextFieldValue()
            historyIndex = history.size
        }
    }

    LaunchedEffect(console) {
        horizontal.scrollTo(0)
        if (consoleLines.isNotEmpty()) listState.scrollToItem(0)
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 2.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                stringResource(Res.string.navigation_console),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(end = 12.dp),
            )
            if (!embedded && status != "Ready") Text(
                status,
                modifier = Modifier.weight(1f).padding(end = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (isRunning && !embedded) Button(onClick = onCancel, modifier = actionModifier) { Text(stringResource(Res.string.console_stop)) }
                PaneAction(stringResource(Res.string.console_clear), RoundedCleaningServices, onClick = onClear)
            }
        }
        val summary = if (errorMessage == null) lastValueSummary else {
            errorMessage.takeUnless { console.endsWith("Error: $it") }
        }
        if (summary != null) {
            Card(
                Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 2.dp),
                colors = CardDefaults.cardColors(
                    containerColor = if (errorMessage == null) MaterialTheme.colorScheme.surfaceVariant
                    else MaterialTheme.colorScheme.errorContainer,
                ),
            ) {
                Text(
                    text = summary,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(10.dp).semantics { liveRegion = LiveRegionMode.Polite },
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        // Anchor the newest output to the input when the keyboard changes the viewport.
        LazyColumn(
            state = listState,
            reverseLayout = true,
            verticalArrangement = Arrangement.Top,
            modifier = Modifier.weight(1f).fillMaxWidth()
                .semantics { contentDescription = outputLabel }
                .padding(horizontal = 16.dp, vertical = 6.dp)
                .horizontalScroll(horizontal),
        ) {
            items(consoleLines.size) { index ->
                val line = consoleLines[consoleLines.lastIndex - index]
                SelectionContainer { Text(
                    text = line,
                    color = MaterialTheme.colorScheme.consoleLineColor(line.text),
                    modifier = if (line.text.startsWith("Error:") || index == 0) {
                        Modifier.semantics { liveRegion = LiveRegionMode.Polite }
                    } else Modifier,
                    style = MaterialTheme.typography.bodyMedium.copy(
                        fontFamily = FontFamily.Monospace,
                        fontSize = 14.sp,
                        lineHeight = 20.sp,
                    ),
                ) }
            }
        }
        val inputLabel = stringResource(Res.string.console_input_label)
        TextField(
            shape = CircleShape,
            colors = TextFieldDefaults.colors(
                focusedContainerColor = MaterialTheme.colorScheme.surfaceContainer,
                unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainer,
                focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
                disabledIndicatorColor = Color.Transparent,
            ),
            leadingIcon = { Icon(RoundedChevronRight, null, tint = MaterialTheme.colorScheme.primary) },
            value = input,
            onValueChange = { input = it },
            modifier = Modifier
                .fillMaxWidth()
                .padding(10.dp)
                .semantics { contentDescription = inputLabel }
                .focusRequester(inputFocus)
                .onPreviewKeyEvent { event ->
                    if (event.type != KeyEventType.KeyDown || history.isEmpty() || isRunning) return@onPreviewKeyEvent false
                    when (event.key) {
                        Key.DirectionUp -> {
                            recall(historyIndex - 1)
                            true
                        }
                        Key.DirectionDown -> {
                            recall(historyIndex + 1)
                            true
                        }
                        else -> false
                    }
                },
            enabled = !isRunning,
            placeholder = {
                Text(stringResource(Res.string.console_input_hint), maxLines = 1, overflow = TextOverflow.Ellipsis)
            },
            textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace, fontSize = 16.sp),
            singleLine = true,
            keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(imeAction = ImeAction.Go, autoCorrectEnabled = false),
            keyboardActions = KeyboardActions(onGo = { submit() }),
            trailingIcon = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    if (history.isNotEmpty()) {
                        IconButton(
                            onClick = { historyOpen = true },
                            enabled = !isRunning,
                            modifier = Modifier.semantics { stateDescription = historyPosition },
                        ) {
                            Icon(RoundedHistory, stringResource(Res.string.console_history), Modifier.size(22.dp))
                        }
                    }
                    FilledIconButton(
                        onClick = ::submit,
                        enabled = input.text.isNotBlank() && !isRunning,
                        modifier = Modifier.padding(end = 4.dp),
                        colors = IconButtonDefaults.filledIconButtonColors(
                            contentColor = MaterialTheme.colorScheme.onPrimary,
                            disabledContainerColor = MaterialTheme.colorScheme.surfaceContainerHighest,
                            disabledContentColor = MaterialTheme.colorScheme.outline,
                        ),
                    ) {
                        Icon(RoundedArrowUpward, contentDescription = stringResource(Res.string.console_run_command))
                    }
                }
            },
        )
    }
}

internal fun ColorScheme.consoleLineColor(line: String) = when {
    line.startsWith("Error:") -> error
    line.startsWith("> ") || line.startsWith("+ ") -> primary
    else -> onSurface
}
