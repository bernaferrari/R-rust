package com.rstudio.mobile.util

/** Respect explicit selections. Only extend a line if its delimiters balance
 * on a later line. Incomplete input must never run the rest of the script. */
internal fun executionTarget(text: String, selectionStart: Int, selectionEnd: Int): String {
    val start = selectionStart.coerceIn(0, text.length)
    val end = selectionEnd.coerceIn(0, text.length)
    if (start != end) return text.substring(minOf(start, end), maxOf(start, end))
    val first = text.lastIndexOf('\n', startIndex = start - 1) + 1
    val lineEnd = text.indexOf('\n', startIndex = start).let { if (it < 0) text.length else it }
    val line = text.substring(first, lineEnd)
    if (lineEnd == text.length || line.none { it in "([{" }) return line

    val closing = ArrayDeque<Char>()
    var quote: Char? = null
    var escape = false
    var comment = false
    for (i in first until text.length) {
        val c = text[i]
        when {
            c == '\n' -> {
                if (quote != null) return line
                if (closing.isEmpty()) return text.substring(first, i)
                comment = false
            }
            comment -> continue
            escape -> escape = false
            quote != null -> when (c) {
                '\\' -> escape = true
                quote -> quote = null
            }
            c == '#' -> comment = true
            c in "\"'`" -> quote = c
            c == '(' -> closing.addLast(')')
            c == '[' -> closing.addLast(']')
            c == '{' -> closing.addLast('}')
            c in ")]}" && closing.removeLastOrNull() != c -> return line
        }
    }
    return if (closing.isEmpty() && quote == null) text.substring(first) else line
}

internal fun nextCodeLine(text: String, cursor: Int, executed: String = ""): Int {
    val lineStart = text.lastIndexOf('\n', startIndex = cursor - 1) + 1
    var offset = maxOf(cursor, lineStart + executed.length)
    while (true) {
        val start = text.indexOf('\n', offset) + 1
        if (start == 0) return cursor
        val end = text.indexOf('\n', start).let { if (it < 0) text.length else it }
        val line = text.substring(start, end).trimStart()
        if (line.isNotEmpty() && !line.startsWith('#')) return start
        offset = start
    }
}
