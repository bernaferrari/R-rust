package com.rstudio.mobile.ui

import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.unit.Density
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.isDisplayed
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@Suppress("DEPRECATION")
@RunWith(AndroidJUnit4::class)
class WorkbenchNavigationAccessibilityTest {
    @get:Rule val compose = createComposeRule()

    private fun nativeTab(label: String): AccessibilityNodeInfo? {
        fun find(node: AccessibilityNodeInfo?): AccessibilityNodeInfo? {
            if (node == null) return null
            if (node.text?.toString() == label || node.contentDescription?.toString() == label) return node
            for (i in 0 until node.childCount) {
                val found = find(node.getChild(i))
                if (found != null) { node.recycle(); return found }
            }
            node.recycle(); return null
        }
        var node = find(InstrumentationRegistry.getInstrumentation().uiAutomation.rootInActiveWindow)
        while (node != null && !node.isClickable) {
            val parent = node.parent; node.recycle(); node = parent
        }
        return node
    }

    private fun activate(label: String) {
        compose.waitUntil(5000) { nativeTab(label)?.let { it.recycle(); true } ?: false }
        nativeTab(label)!!.let { assertTrue(it.performAction(AccessibilityNodeInfo.ACTION_CLICK)); it.recycle() }
    }

    @Test fun compactDestinationsKeepNativeNamesSelectionAndExactCallbacks() {
        val selected = mutableStateOf(Destination.Editor)
        val calls = mutableListOf<Destination>()
        compose.setContent { MaterialTheme {
            WorkbenchNavigationBar(selected.value) { calls += it; selected.value = it }
        } }
        compose.onNodeWithText("Editor").assertIsSelected()
        for ((label, destination) in listOf("Console" to Destination.Console, "Inspect" to Destination.Inspect, "Files" to Destination.Files, "Editor" to Destination.Editor)) {
            compose.onNodeWithText(label).assertHeightIsAtLeast(48.dp).assertWidthIsAtLeast(48.dp)
                .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab))
            activate(label)
            compose.onNodeWithText(label).assertIsSelected()
            compose.runOnIdle { assertEquals(destination, selected.value) }
        }
        compose.runOnIdle { assertEquals(listOf(Destination.Console, Destination.Inspect, Destination.Files, Destination.Editor), calls) }
    }

    @Test fun inspectorTabsAreEvenlySpacedOnANarrowPhone() = checkInspectorSpacing(1f)

    @Test fun scrollingInspectorKeepsEqualWidthsAtDoubleTextSize() = checkInspectorSpacing(2f)

    private fun checkInspectorSpacing(fontScale: Float) {
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, fontScale)) {
                WorkbenchTheme(dark = false) {
                    // A 320 dp screen with 8 dp gutters on each side.
                    Box(Modifier.width(304.dp)) { InspectorTabs(InspectTab.Environment) {} }
                }
            }
        }
        compose.onNodeWithContentDescription("Objects in environment").assertIsSelected()
        val bounds = listOf("Data", "Plots", "Objects", "Packages", "Help").map {
            compose.onNodeWithText(it).assertHeightIsAtLeast(48.dp).assertWidthIsAtLeast(48.dp)
                .getUnclippedBoundsInRoot()
        }
        val step = (bounds.first().right - bounds.first().left).value
        bounds.forEach { assertEquals(step, (it.right - it.left).value, 1f) }
        bounds.zipWithNext().forEach { (a, b) ->
            assertEquals(step, (b.left - a.left).value, 1f)
        }
        if (fontScale == 1f) {
            assertEquals(296f, (bounds.last().right - bounds.first().left).value, 1f)
        } else {
            assertTrue(step * bounds.size > 296f)
            compose.onNodeWithText("Help").performScrollTo()
            assertTrue(compose.onNodeWithText("Help").isDisplayed())
        }
    }

    @Test fun inspectorCanScrollToHelpThenKeyboardNavigateToPackages() {
        val selected = mutableStateOf(InspectTab.Data)
        val calls = mutableListOf<InspectTab>()
        compose.setContent { MaterialTheme { InspectorTabs(selected.value) { calls += it; selected.value = it } } }
        compose.onNodeWithText("Data").assertIsSelected()
        val help = compose.onNodeWithText("Help")
        if (!help.isDisplayed()) help.performScrollTo()
        help.assertHeightIsAtLeast(48.dp).assertWidthIsAtLeast(48.dp)
        activate("Help")
        compose.onNodeWithText("Help").assertIsSelected()
        val packages = compose.onNodeWithText("Packages")
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        var reached = false
        for (attempt in 0 until 12) {
            instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_TAB)
            compose.waitForIdle()
            reached = try { packages.assertIsFocused(); true } catch (_: AssertionError) { false }
            if (reached) break
        }
        assertTrue("Hardware Tab must reach inspector Packages", reached)
        instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_ENTER)
        packages.assertIsSelected()
        compose.runOnIdle { assertEquals(listOf(InspectTab.Help, InspectTab.Packages), calls) }
    }

    @Test fun tabletToolbarKeepsEvenIconSpacingAndNamesEveryTool() {
        val active = mutableStateOf(InspectTab.Plots)
        val calls = mutableListOf<InspectTab>()
        compose.setContent { MaterialTheme {
            ToolWindowBar(active.value) { calls += it; active.value = it }
        } }
        compose.onNodeWithText("Inspect").assertDoesNotExist()
        val labels = listOf("Data", "Plots", "Objects", "Packages", "Help", "Files")
        val positions = labels.map { label ->
            compose.onNodeWithText(label).assertDoesNotExist()
            compose.onNodeWithContentDescription(label).assertHeightIsAtLeast(48.dp).assertWidthIsAtLeast(48.dp)
                .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab))
                .getUnclippedBoundsInRoot().left.value
        }
        val step = positions[1] - positions[0]
        positions.zipWithNext().forEach { (a, b) -> assertEquals(step, b - a, 1f) }
        compose.onNodeWithContentDescription("Plots").assertIsSelected()
        activate("Files")
        compose.onNodeWithContentDescription("Files").assertIsSelected()
        activate("Plots")
        compose.onNodeWithContentDescription("Plots").assertIsSelected()
        compose.runOnIdle { assertEquals(listOf(InspectTab.Files, InspectTab.Plots), calls) }
    }
}
