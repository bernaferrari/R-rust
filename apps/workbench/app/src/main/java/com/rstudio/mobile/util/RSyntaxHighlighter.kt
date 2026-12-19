package com.rstudio.mobile.util

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight

object RSyntaxHighlighter {

    // Control-flow and declaration keywords
    private val KEYWORDS = setOf(
        "function", "if", "else", "for", "while", "repeat", "break", "next",
        "return", "in", "library", "require", "source",
    )

    // Special constants
    private val CONSTANTS = setOf(
        "TRUE", "FALSE", "NULL", "NA", "Inf", "NaN", "T", "F",
        "NA_real_", "NA_integer_", "NA_character_", "NA_complex_",
    )

    // Assignment / pipe operators (multi-char, checked before single-char fallback)
    private val MULTI_CHAR_OPS = listOf("<<-", "->>", "<-", "->", "|>", "%%", "%/%", "!=", "==", ">=", "<=", "&&", "||")

    fun highlight(text: AnnotatedString, dark: Boolean = false): AnnotatedString {
        val keyword = if (dark) Color(0xFFCEAEFF) else Color(0xFF7433AC)
        val constant = if (dark) Color(0xFF7EDCCA) else Color(0xFF006F67)
        val string = if (dark) Color(0xFFFFB993) else Color(0xFFAC4224)
        val number = if (dark) Color(0xFF8DE4CD) else Color(0xFF007466)
        val comment = if (dark) Color(0xFF98ADC7) else Color(0xFF596E88)
        val function = if (dark) Color(0xFF93C4FF) else Color(0xFF155CC4)
        return buildAnnotatedString {
            append(text)
            val input = text.text
            val len = input.length
            var pos = 0

            while (pos < len) {
                val ch = input[pos]
                when {
                    // ── Comments ──────────────────────────────────
                    ch == '#' -> {
                        val end = input.indexOf('\n', pos).takeIf { it != -1 } ?: len
                        addStyle(SpanStyle(color = comment, fontStyle = FontStyle.Italic), pos, end)
                        pos = end
                    }

                    // ── Strings (single / double quoted) ─────────
                    ch == '"' || ch == '\'' -> {
                        val quote = ch
                        var i = pos + 1
                        while (i < len) {
                            if (input[i] == '\\') {
                                // A draft can end halfway through an escape.
                                i += if (i + 1 < len) 2 else 1
                                continue
                            }
                            if (input[i] == quote) { i++; break }
                            i++
                        }
                        addStyle(SpanStyle(color = string), pos, i)
                        pos = i
                    }

                    // ── Numbers: hex, scientific, complex, integer suffix, float ──
                    ch.isDigit() || (ch == '.' && pos + 1 < len && input[pos + 1].isDigit()) -> {
                        val start = pos
                        if (ch == '0' && pos + 1 < len && input[pos + 1].lowercaseChar() == 'x') {
                            // hex literal  0xFF
                            pos += 2
                            while (pos < len && input[pos].isHexDigit()) pos++
                        } else {
                            // integer / float part
                            while (pos < len && (input[pos].isDigit() || input[pos] == '.')) pos++
                            // scientific notation  1e-5  3.14E+2
                            if (pos < len && input[pos].lowercaseChar() == 'e') {
                                pos++
                                if (pos < len && (input[pos] == '+' || input[pos] == '-')) pos++
                                while (pos < len && input[pos].isDigit()) pos++
                            }
                        }
                        // R integer suffix  1L
                        if (pos < len && input[pos] == 'L') pos++
                        // complex suffix  2+3i  (only the trailing 'i')
                        if (pos < len && input[pos] == 'i') pos++
                        addStyle(SpanStyle(color = number), start, pos)
                    }

                    // ── Identifiers: keywords / constants / function calls ──
                    ch.isLetter() || ch == '.' || ch == '_' -> {
                        val start = pos
                        while (pos < len && (input[pos].isLetterOrDigit() || input[pos] == '.' || input[pos] == '_')) pos++
                        val word = input.substring(start, pos)

                        // Peek ahead past whitespace to detect function call  foo(
                        val peekIdx = (pos until len).firstOrNull { !input[it].isWhitespace() }

                        when {
                            word in KEYWORDS -> addStyle(
                                SpanStyle(color = keyword, fontWeight = FontWeight.Bold), start, pos,
                            )
                            word in CONSTANTS -> addStyle(
                                SpanStyle(color = constant, fontWeight = FontWeight.Bold), start, pos,
                            )
                            word == "..." -> addStyle(
                                SpanStyle(color = constant, fontWeight = FontWeight.Bold), start, pos,
                            )
                            peekIdx != null && input[peekIdx] == '(' -> addStyle(
                                SpanStyle(color = function), start, pos,
                            )
                        }
                    }

                    // ── Multi-character operators  <<-  ->  |>  etc. ──
                    else -> {
                        val matched = MULTI_CHAR_OPS.firstOrNull { op ->
                            input.startsWith(op, pos)
                        }
                        if (matched != null) {
                            addStyle(SpanStyle(color = keyword, fontWeight = FontWeight.Bold), pos, pos + matched.length)
                            pos += matched.length
                        } else {
                            pos++
                        }
                    }
                }
            }
        }
    }

    private fun Char.isHexDigit(): Boolean =
        this in '0'..'9' || this in 'a'..'f' || this in 'A'..'F'
}
