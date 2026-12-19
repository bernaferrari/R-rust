package com.rstudio.mobile.util

import org.junit.Assert.assertEquals
import org.junit.Test

class EditorExecutionTest {
    @Test
    fun caretBeforeInitialNewlineDoesNotProduceAnInvalidRange() {
        assertEquals("", executionTarget("\nx <- 1", 0, 0))
    }

    @Test
    fun selectedTextWins() {
        assertEquals("sum(x)", executionTarget("x <- 1\nsum(x)", 7, 13))
    }

    @Test
    fun collapsedSelectionRunsCurrentLine() {
        assertEquals("sum(x)", executionTarget("x <- 1\nsum(x)\nprint(x)", 10, 10))
    }

    @Test
    fun reverseSelectionIsSupported() {
        assertEquals("x <- 1", executionTarget("x <- 1\nsum(x)", 6, 0))
    }

    @Test
    fun blankLineDoesNotExecuteTheWholeDocument() {
        assertEquals("", executionTarget("x <- 1\n\nsum(x)", 7, 7))
    }

    @Test
    fun steppingSkipsCommentsAndBlankLinesAndStopsAtTheEnd() {
        val text = "x <- 1\n  # a comment\n\nprint(x)\n"
        val next = text.indexOf("print")
        assertEquals(next, nextCodeLine(text, 2))
        assertEquals(next, nextCodeLine(text, next))
    }
}
