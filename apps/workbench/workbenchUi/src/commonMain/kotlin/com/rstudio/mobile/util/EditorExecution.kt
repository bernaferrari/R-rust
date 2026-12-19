package com.rstudio.mobile.util

internal fun executionTarget(text: String, selectionStart: Int, selectionEnd: Int): String {
    val start = selectionStart.coerceIn(0, text.length)
    val end = selectionEnd.coerceIn(0, text.length)
    if (start != end) return text.substring(minOf(start, end), maxOf(start, end))
    val lineStart = text.lastIndexOf('\n', startIndex = start - 1) + 1
    val lineEnd = text.indexOf('\n', startIndex = start).let { if (it < 0) text.length else it }
    // A blank line must never rerun a script with file writes or other side effects.
    return text.substring(lineStart, lineEnd)
}

internal fun nextCodeLine(text: String, cursor: Int): Int {
    var offset = cursor
    while (true) {
        val start = text.indexOf('\n', offset) + 1
        if (start == 0) return cursor
        val line = executionTarget(text, start, start).trimStart()
        if (line.isNotEmpty() && !line.startsWith('#')) return start
        offset = start
    }
}
