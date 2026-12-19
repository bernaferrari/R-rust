package com.rstudio.mobile.components

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import kotlin.test.*

class EditingTest {
    private fun typed(text: String) = TextFieldValue(text, TextRange(text.length))

    @Test
    fun completeOnlyTheIdentifierAndLeaveCaretInsideTheCall() {
        val before = typed("x <- mea")
        val option = completions(before, emptyList()).first { it.name == "mean" }
        val after = option.insert(before)
        assertEquals("x <- mean()", after.text)
        assertEquals(TextRange(10), after.selection)
        val existing = TextFieldValue("x <- mea(v)", before.selection)
        assertEquals("x <- mean(v)", option.insert(existing).text)
    }

    @Test
    fun objectsWinAndStringsAndCommentsAreLeftAlone() {
        val names = listOf("weather", "mean")
        val before = typed("sum(we")
        assertEquals("sum(weather", completions(before, names).first().insert(before).text)
        assertFalse(completions(typed("me"), names).first().function)
        for (sample in listOf("# we", "print(\"we", "obj\$we", "data@we", "1.0")) {
            assertTrue(completions(typed(sample), names).isEmpty())
        }
    }

    @Test
    fun consecutiveTypingIsOneUndoAndANewChangeDropsRedo() {
        val history = EditHistory()
        history.edit(typed(""), typed("m"), true)
        history.edit(typed("m"), typed("me"), true)
        history.edit(typed("me"), typed("mean()"))
        assertEquals(typed("me"), history.restore(typed("mean()"), false))
        assertEquals(typed(""), history.restore(typed("me"), false))
        assertEquals(typed("me"), history.restore(typed(""), true))
        history.edit(typed("me"), typed("median()"))
        assertFalse(history.canRedo)
    }

    @Test
    fun closingAndReloadingDiscardOnlyTheRelevantHistory() {
        val sessions = EditorSessions()
        val a = sessions.resume("a", "")
        a.edit(typed(""), typed("abc"))
        val b = sessions.resume("b", "")
        b.edit(typed(""), typed("b"))
        sessions.retain(setOf("a"))
        assertSame(a, sessions.resume("a", "abc"))
        assertNotSame(b, sessions.resume("b", "b"))
        assertNotSame(a, sessions.resume("a", "xyz"))
    }

    @Test
    fun returnInsidePairedBracesKeepsTheClosingBraceOnItsOwnLine() {
        val before = TextFieldValue("  {}", TextRange(3))
        val after = TextFieldValue("  {\n}", TextRange(4))
        assertEquals(TextFieldValue("  {\n    \n  }", TextRange(8)), indentNewLine(before, after))
        val paste = typed("  a\nb\nc")
        assertEquals(paste, indentNewLine(typed("  a"), paste))
    }
}
