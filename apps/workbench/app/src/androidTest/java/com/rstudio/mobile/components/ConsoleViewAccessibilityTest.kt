package com.rstudio.mobile.components

import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.pressKey
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ConsoleViewAccessibilityTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun embeddedConsoleDoesNotRepeatTheEditorStatus() {
        compose.setContent {
            MaterialTheme {
                ConsoleView("", emptyList(), null, null, false, "Ready", {}, {}, {}, embedded = true)
            }
        }
        compose.onNodeWithText("Console").assertExists()
        compose.onNodeWithText("Ready").assertDoesNotExist()
        compose.onNodeWithContentDescription("Command history").assertDoesNotExist()
        compose.onNodeWithText("Clear").assertExists()
    }

    private fun assertInput(expected: String) {
        compose.onNode(hasSetTextAction()).assert(SemanticsMatcher("console input equals $expected") {
            it.config[SemanticsProperties.EditableText].text == expected
        })
    }

    @Test
    fun consoleSubmitRequiresCodeAndResetsAfterTapOrKeyboardAction() {
        val evaluated = mutableListOf<String>()
        compose.setContent {
            MaterialTheme {
                ConsoleView("", emptyList(), null, null, false, "Ready", { evaluated.add(it) }, {}, {})
            }
        }
        val input = compose.onNodeWithContentDescription("R console")
        val run = compose.onNodeWithContentDescription("Run console command")
        run.assertIsNotEnabled()
        input.performClick().performTextInput("   ")
        run.assertIsNotEnabled()
        input.performTextInput("2 + 2")
        run.assertIsEnabled().performClick()
        assertInput("")
        run.assertIsNotEnabled()
        input.performClick().performTextInput("mean(1:5)")
        input.performImeAction()
        assertInput("")
        run.assertIsNotEnabled()
        compose.runOnIdle { assertEquals(listOf("2 + 2", "mean(1:5)"), evaluated) }
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun touchFocusedHistoryHandlesBoundedReplacementAndRestoresDraft() {
        val history = mutableStateOf(listOf("older()", "latest()"))
        val evaluated = mutableListOf<String>()
        compose.setContent {
            MaterialTheme {
                ConsoleView("", history.value, null, null, false, "Ready", {
                    evaluated.add(it)
                    history.value = listOf("latest()", it)
                }, {}, {})
            }
        }
        val input = compose.onNode(hasSetTextAction())
        input.performClick().assertIsFocused().performTextInput("new()")
        compose.onNodeWithContentDescription("Run console command").performClick()
        assertInput("")
        input.performClick().assertIsFocused().performKeyInput { pressKey(Key.DirectionUp) }
        assertInput("new()")
        input.performKeyInput { pressKey(Key.DirectionDown) }
        assertInput("")
        input.performTextInput("draft()")
        input.performKeyInput { pressKey(Key.DirectionUp); pressKey(Key.DirectionUp); pressKey(Key.DirectionUp) }
        assertInput("latest()")
        input.performKeyInput { pressKey(Key.DirectionDown); pressKey(Key.DirectionDown) }
        assertInput("draft()")
        compose.runOnIdle { assertEquals(listOf("new()"), evaluated) }
    }

    @Test
    fun historyRecallsWithoutRunningAndRestoresTheOriginalDraft() {
        var evaluated = 0
        compose.setContent {
            MaterialTheme {
                ConsoleView("", listOf("older()", "latest()"), null, null, false, "Ready", { evaluated++ }, {}, {})
            }
        }
        val input = compose.onNodeWithContentDescription("R console")
        val history = compose.onNodeWithContentDescription("Command history")
        input.performClick().performTextInput("draft()")
        history.performClick()
        val latest = compose.onNodeWithText("latest()").assertIsDisplayed()
        val older = compose.onNodeWithText("older()").assertIsDisplayed()
        assertTrue(latest.fetchSemanticsNode().boundsInRoot.top < older.fetchSemanticsNode().boundsInRoot.top)
        older.performClick()
        assertInput("older()")
        input.assertIsFocused().performTextInput(" + 1")
        assertInput("older() + 1")
        history.assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Command 1 of 2"))
        history.performClick()
        compose.onNodeWithText("latest()").performClick()
        assertInput("latest()")
        history.performClick()
        compose.onNodeWithText("Current draft").performClick()
        assertInput("draft()")
        history.assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Current draft"))
        history.performClick()
        compose.onNodeWithContentDescription("Close command history").performClick()
        assertInput("draft()")
        compose.runOnIdle { assertEquals(0, evaluated) }
    }

    @Test
    fun historySearchFindsOlderCommandsAndKeepsDuplicateEntriesSeparate() {
        val commands = listOf("mean(iris)") + List(12) { "print(1)" }
        compose.setContent {
            MaterialTheme {
                ConsoleView("", commands, null, null, false, "Ready", {}, {}, {})
            }
        }
        compose.onNodeWithContentDescription("Command history").performClick()
        val query = compose.onNodeWithText("Search commands")
        query.performClick().performTextInput("nothing")
        compose.onNodeWithText("No matching commands").assertIsDisplayed()
        compose.onNodeWithContentDescription("Clear search").performClick()
        query.performTextInput("IRIS")
        compose.onNodeWithText("mean(iris)").performClick()
        assertInput("mean(iris)")
    }

    @Test
    fun wideOutputPansAcrossColumnsAndNewCommandsReturnToThePrompt() {
        val output = mutableStateOf("header".padEnd(200) + "last column\n" + "row".padEnd(200) + "42")
        compose.setContent {
            MaterialTheme {
                ConsoleView(output.value, emptyList(), null, null, false, "Ready", {}, {}, {})
            }
        }
        val transcript = compose.onNodeWithContentDescription("Console output")
        fun scrollRange() = transcript.fetchSemanticsNode().config[SemanticsProperties.HorizontalScrollAxisRange]
        assertTrue(scrollRange().maxValue() > 0f)
        transcript.performSemanticsAction(SemanticsActions.ScrollBy) { it(240f, 0f) }
        compose.waitForIdle()
        assertTrue(scrollRange().value() > 0f)
        compose.runOnIdle { output.value += "\n> 1 + 1\n[1] 2" }
        compose.waitForIdle()
        assertEquals(0f, scrollRange().value())
    }

    private data class AccessibleNode(val text: String?, val label: String?, val clickable: Boolean, val liveRegion: Int)

    private fun accessibilityNodes(): List<AccessibleNode> {
        val result = mutableListOf<AccessibleNode>()
        fun visit(node: AccessibilityNodeInfo?) {
            if (node == null) return
            result += AccessibleNode(node.text?.toString(), node.contentDescription?.toString(), node.isClickable, node.liveRegion)
            for (index in 0 until node.childCount) visit(node.getChild(index))
            @Suppress("DEPRECATION")
            node.recycle()
        }
        visit(InstrumentationRegistry.getInstrumentation().uiAutomation.rootInActiveWindow)
        return result
    }

    @Test
    fun runningConsoleExportsHonestStatusErrorAndOutputSemantics() {
        var cancellations = 0
        var clears = 0
        compose.setContent {
            MaterialTheme {
                ConsoleView("first line\nsecond line", listOf("older()"), null, "calculation failed", true, "Running", {}, { clears++ }, { cancellations++ })
            }
        }
        compose.onNodeWithText("Running").assertHasNoClickAction().assert(
            SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite)
        )
        compose.onNodeWithText("calculation failed").assert(
            SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite)
        )
        compose.onNodeWithContentDescription("R console").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Run console command").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Command history").assertIsNotEnabled()
        compose.onNodeWithText("Stop").performClick()
        compose.onNodeWithText("Clear").performClick()
        compose.waitUntil(timeoutMillis = 5_000) {
            accessibilityNodes().any { it.label == "Console output" }
        }
        val nodes = accessibilityNodes()
        assertTrue(nodes.any { it.text == "Running" && !it.clickable && it.liveRegion == View.ACCESSIBILITY_LIVE_REGION_POLITE })
        assertTrue(nodes.any { it.text == "calculation failed" && it.liveRegion == View.ACCESSIBILITY_LIVE_REGION_POLITE })
        assertTrue(nodes.any { it.text == "first line" })
        assertTrue(nodes.any { it.text == "second line" })
        compose.runOnIdle {
            assertEquals(1, cancellations)
            assertEquals(1, clears)
        }
    }
}
