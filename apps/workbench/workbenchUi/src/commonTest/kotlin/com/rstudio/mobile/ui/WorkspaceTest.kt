package com.rstudio.mobile.ui

import kotlin.test.Test
import kotlin.test.assertEquals

class WorkspaceTest {
    @Test
    fun draggingUpEnlargesTheOutputInProportionToPaneHeight() {
        assertEquals(.48f, outputFraction(.38f, -80f, 800f), .0001f)
        assertEquals(.28f, outputFraction(.38f, 160f, 1600f), .0001f)
    }

    @Test
    fun extremesAndZeroHeightLeaveBothPanesAvailable() {
        assertEquals(.68f, outputFraction(.38f, -600f, 400f))
        assertEquals(.24f, outputFraction(.38f, 600f, 400f))
        assertEquals(.38f, outputFraction(.38f, 20f, 0f))
    }

    @Test
    fun tabletSplitAdaptsWithoutLosingTheEqualSplit() {
        val narrow = editorWidthRange(764f)
        assertEquals(.5f, .5f.coerceIn(narrow))
        assertEquals(360f, (1 - narrow.endInclusive) * 764f, .01f)
        val wide = editorWidthRange(1100f)
        assertEquals(.6f, .6f.coerceIn(wide))
        assertEquals(.5f, .5f.coerceIn(wide))
        assertEquals(.5f, .6f.coerceIn(editorWidthRange(0f)))
    }
}
