package com.rstudio.mobile.util

import kotlin.test.assertEquals
import kotlin.test.Test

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

    @Test
    fun runBlockRespectsNestedCallsQuotesAndComments() {
        val block = "answer <- list(\n  x = c(1, 2), # )\n  y = ')',\n  z = df[[1]]\n)"
        val text = block + "\n# next\nprint(answer)"
        assertEquals(block, executionTarget(text, 4, 4))
        assertEquals(text.indexOf("print"), nextCodeLine(text, 4, block))
        assertEquals("answer", executionTarget(text, 0, 6))
    }

    @Test
    fun unbalancedInputNeverSwallowsTheFollowingScript() {
        assertEquals("x <- c(", executionTarget("x <- c(\nother <- 2", 0, 0))
        assertEquals("x <- c(]", executionTarget("x <- c(]\nother <- 2", 0, 0))
        assertEquals("# example (", executionTarget("# example (\nother <- 2\n)", 0, 0))
    }
}
