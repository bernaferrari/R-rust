package com.rstudio.mobile.util

import androidx.compose.ui.text.AnnotatedString
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.test.Test

class RSyntaxHighlighterTest {
    @Test
    fun partialStringEscapesNeverStylePastTheEndOfTheDraft() {
        for (quote in listOf('"', '\'')) {
            val source = "x <- $quote" + "a\\$quote" + "b\\\\$quote"
            for (length in 0..source.length) {
                val draft = source.take(length)
                val highlighted = RSyntaxHighlighter.highlight(AnnotatedString(draft))
                assertEquals(draft, highlighted.text)
                assertTrue(highlighted.spanStyles.all { it.start in 0..it.end && it.end <= draft.length })
            }
        }
    }
}
