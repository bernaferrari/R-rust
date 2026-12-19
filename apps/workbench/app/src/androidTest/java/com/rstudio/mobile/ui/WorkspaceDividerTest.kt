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
                    Box(Modifier.testTag("output")) {
                        TextButton(onClick = toggle) { Text(if (collapsed) "Restore" else "Collapse") }
                    }
                }
            }
        }
        val handle = compose.onNodeWithContentDescription("Output pane height")
        val source = compose.onNodeWithTag("source")
        val collapse = compose.onNodeWithText("Collapse")
        val initial = handle.assertHeightIsAtLeast(48.dp).getUnclippedBoundsInRoot()
        val upperEdge = source.getUnclippedBoundsInRoot().bottom
        val lowerEdge = compose.onNodeWithTag("output").getUnclippedBoundsInRoot().top
        org.junit.Assert.assertEquals(32f, (lowerEdge - upperEdge).value, 1f)
        org.junit.Assert.assertEquals((upperEdge + lowerEdge).value, (initial.top + initial.bottom).value, 1f)
        handle.performTouchInput { swipe(center, center - Offset(0f, height.toFloat())) }
        assertTrue(handle.getUnclippedBoundsInRoot().top < initial.top)
        handle.performSemanticsAction(SemanticsActions.SetProgress) { it(.24f) }
        assertTrue(handle.getUnclippedBoundsInRoot().top >= initial.top)
        collapse.performClick()
        handle.assertDoesNotExist()
        compose.onNodeWithText("Restore").performClick()
        handle.assertIsDisplayed()
    }

    @Test fun tabletGripTradesEditorWidthForPlotSpaceAndSupportsAnEqualSplit() {
        compose.setContent {
            MaterialTheme {
                TabletWorkspace(editor = {
                    Box(Modifier.fillMaxSize().testTag("editor"))
                }) {
                    Box(Modifier.fillMaxSize().testTag("tools"))
                }
            }
        }
        val grip = compose.onNodeWithContentDescription("Editor pane width").assertWidthIsAtLeast(48.dp)
        val editor = compose.onNodeWithTag("editor")
        val tools = compose.onNodeWithTag("tools")
        val original = grip.getUnclippedBoundsInRoot()
        grip.performSemanticsAction(SemanticsActions.SetProgress) { it(.5f) }
        val left = editor.getUnclippedBoundsInRoot()
        val right = tools.getUnclippedBoundsInRoot()
        org.junit.Assert.assertEquals(32f, (right.left - left.right).value, 1f)
        org.junit.Assert.assertEquals((left.right - left.left).value, (right.right - right.left).value, 1f)
        if (right.right >= 840.dp) {
            assertTrue(left.right < original.left)
            grip.performTouchInput { swipe(center, center + Offset(width.toFloat(), 0f)) }
            assertTrue(editor.getUnclippedBoundsInRoot().right > left.right)
        }
    }
}
