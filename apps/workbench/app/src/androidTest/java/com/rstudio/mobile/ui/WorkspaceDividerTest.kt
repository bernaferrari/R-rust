package com.rstudio.mobile.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.TextButton
import androidx.compose.material3.Text
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class WorkspaceDividerTest {
    @get:Rule val compose = createComposeRule()

    @Test fun gripOwnsItsSpaceAndResizesWithoutActivatingPaneControls() {
        compose.setContent {
            MaterialTheme {
                EditorWorkspace(keyboardOpen = false, compact = true, source = {
                    Box(Modifier.fillMaxSize().testTag("source"))
                }) { collapsed, toggle ->
                    TextButton(onClick = toggle) { Text(if (collapsed) "Restore" else "Collapse") }
                }
            }
        }
        val handle = compose.onNodeWithContentDescription("Output pane height")
        val source = compose.onNodeWithTag("source")
        val collapse = compose.onNodeWithText("Collapse")
        val initial = handle.assertHeightIsAtLeast(48.dp).getUnclippedBoundsInRoot()
        assertTrue(initial.top >= source.getUnclippedBoundsInRoot().bottom)
        assertTrue(initial.bottom <= collapse.getUnclippedBoundsInRoot().top)
        handle.performTouchInput { swipe(center, center - Offset(0f, height.toFloat())) }
        assertTrue(handle.getUnclippedBoundsInRoot().top < initial.top)
        handle.performSemanticsAction(SemanticsActions.SetProgress) { it(.24f) }
        assertTrue(handle.getUnclippedBoundsInRoot().top >= initial.top)
        collapse.performClick()
        handle.assertDoesNotExist()
        compose.onNodeWithText("Restore").performClick()
        handle.assertIsDisplayed()
    }
}
