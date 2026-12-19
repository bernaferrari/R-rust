package com.rstudio.mobile.components

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Test

class EditorKeysTest {
    @Test fun delimitersWrapReversedSelectionAndKeepCaretInside() {
        val value = TextFieldValue("meanx + y", TextRange(5, 4)).insertRKey("()")
        assertEquals("mean(x) + y", value.text)
        assertEquals(TextRange(6), value.selection)
    }

    @Test fun assignmentAndPipeAreSpacedAndReplaceTheSelection() {
        val value = TextFieldValue("x?", TextRange(1, 2)).insertRKey("<-")
        assertEquals("x <- ", value.text)
        assertEquals(TextRange(5), value.selection)
        assertEquals("x |> ", TextFieldValue("x", TextRange(1)).insertRKey("|>").text)
    }
}
