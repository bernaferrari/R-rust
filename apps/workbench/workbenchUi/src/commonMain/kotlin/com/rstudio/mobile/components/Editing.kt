package com.rstudio.mobile.components

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue

/** Keep short per-document histories in memory only. Scripts are saved separately. */
class EditorSessions {
    private val open = linkedMapOf<String, EditHistory>()

    internal fun resume(id: String, text: String): EditHistory {
        val previous = open.remove(id)
        val history = previous?.takeIf { it.current?.text == text } ?: EditHistory()
        open[id] = history
        if (open.size > 8) open.remove(open.keys.first())
        return history
    }

    fun retain(ids: Set<String>) {
        open.keys.retainAll(ids)
    }
}

internal class EditHistory {
    private val past = ArrayDeque<TextFieldValue>()
    private val future = ArrayDeque<TextFieldValue>()
    private var chars = 0
    private var typing = false
    var current: TextFieldValue? = null
        private set
    var canUndo by mutableStateOf(false)
        private set
    var canRedo by mutableStateOf(false)
        private set

    private fun snapshot(value: TextFieldValue) = value.copy(composition = null)

    fun edit(before: TextFieldValue, after: TextFieldValue, fromKey: Boolean = false) {
        val single = fromKey && before.selection.collapsed && after.selection.collapsed &&
            after.text.length == before.text.length + 1 && after.selection.start == before.selection.end + 1 &&
            after.text[before.selection.end].isLetterOrDigit()
        if (before.text != after.text) {
            chars -= future.sumOf { it.text.length }
            future.clear()
            if (!single || !typing || current?.selection != before.selection) {
                past.addLast(snapshot(before))
                chars += before.text.length
                while (past.size > 80 || chars > 500_000) chars -= past.removeFirst().text.length
            }
        }
        typing = single
        update(after)
    }

    fun restore(before: TextFieldValue, redo: Boolean): TextFieldValue {
        val source = if (redo) future else past
        val destination = if (redo) past else future
        val restored = source.removeLastOrNull() ?: return before
        destination.addLast(snapshot(before))
        chars += before.text.length - restored.text.length
        while (chars > 500_000) chars -= destination.removeFirst().text.length
        typing = false
        update(restored)
        return restored
    }

    private fun update(value: TextFieldValue) {
        current = snapshot(value)
        canUndo = past.isNotEmpty()
        canRedo = future.isNotEmpty()
    }
}

internal data class Completion(val name: String, val function: Boolean, val start: Int) {
    fun insert(value: TextFieldValue): TextFieldValue {
        val end = value.selection.end
        val addCall = function && value.text.getOrNull(end) != '('
        val next = value.text.replaceRange(start, end, if (addCall) "$name()" else name)
        return TextFieldValue(next, TextRange(start + name.length + if (addCall) 1 else 0))
    }
}

private fun Char.isNamePart() = isLetterOrDigit() || this == '.' || this == '_'

internal fun completions(value: TextFieldValue, objects: List<String>): List<Completion> {
    val text = value.text
    val end = value.selection.end
    if (!value.selection.collapsed || text.getOrNull(end)?.isNamePart() == true) return emptyList()
    var start = end
    while (start > 0 && text[start - 1].isNamePart()) start--
    if (end - start < 2 || text[start].isDigit() || text.getOrNull(start - 1) in listOf('$', '@')) return emptyList()
    var quote: Char? = null
    var escaped = false
    for (i in (text.lastIndexOf('\n', start - 1) + 1) until start) {
        val c = text[i]
        when {
            escaped -> escaped = false
            quote != null -> when (c) {
                quote -> quote = null
                '\\' -> escaped = true
            }
            c in "'\"`" -> quote = c
            c == '#' -> return emptyList()
        }
    }
    if (quote != null) return emptyList()
    val prefix = text.substring(start, end)
    val variables = objects.filter { it != prefix && it.startsWith(prefix) && it.all { c -> c.isNamePart() } }
        .map { Completion(it, false, start) }
    val functions = HELP_TOPICS.asSequence().map { it.name }
        .filter { it.startsWith(prefix, ignoreCase = true) && it !in objects }
        .map { Completion(it, true, start) }
    return (variables + functions).distinctBy { it.name }.take(6)
}

/** Indent a single Return, leaving pastes and IME composition unchanged. */
internal fun indentNewLine(before: TextFieldValue, after: TextFieldValue): TextFieldValue {
    val at = before.selection.start
    if (!before.selection.collapsed || after.composition != null || after.selection != TextRange(at + 1) ||
        after.text.length != before.text.length + 1 || after.text.getOrNull(at) != '\n') return after
    val start = before.text.lastIndexOf('\n', at - 1) + 1
    val prefix = before.text.substring(start, at)
    val indent = prefix.takeWhile { it == ' ' || it == '\t' }
    val close = when (prefix.trimEnd().lastOrNull()) {
        '{' -> '}'
        '(' -> ')'
        '[' -> ']'
        else -> null
    }
    val inner = if (close == null) indent else "$indent  "
    val suffix = if (close != null && before.text.getOrNull(at) == close) "\n$indent" else ""
    return TextFieldValue(after.text.replaceRange(at + 1, at + 1, inner + suffix), TextRange(at + 1 + inner.length))
}
