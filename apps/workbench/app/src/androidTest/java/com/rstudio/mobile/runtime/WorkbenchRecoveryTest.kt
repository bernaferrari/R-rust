package com.rstudio.mobile.runtime

import android.content.Context
import androidx.core.content.FileProvider
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.rstudio.mobile.MainActivity
import com.rstudio.mobile.data.ProjectRepository
import java.io.File
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class WorkbenchRecoveryTest {
    @Test
    fun starterScriptProducesOnePlotAndOneTranscriptAndDoesNotReplayOnInspection() = isolatedSession {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var model: RStudioRuntime
            scenario.onActivity {
                model = it.runtime
                model.runCurrentCode()
            }
            val result = model.await { !it.isRunning && (it.errorMessage != null || it.environment.any { entry -> entry.name == "weather" }) }
            assertNull(result.errorMessage)
            assertEquals(1, result.plots.size)
            assertTrue(result.showPlotOutput)
            assertEquals(1, result.console.lines().count { it.startsWith("[1] 22.42857") })
            scenario.onActivity { model.inspectEnvironment("weather") }
            val inspected = model.await { !it.isRunning }
            assertNull(inspected.errorMessage)
            assertEquals(7, inspected.dataTable?.totalRows)
            assertEquals(listOf("day", "temp"), inspected.dataTable?.columns)
            assertEquals(1, inspected.plots.size)
            scenario.onActivity { model.runCode("mean(temp)") }
            val textResult = model.await { state ->
                !state.isRunning && (state.errorMessage != null ||
                    state.console.lines().count { it.startsWith("[1] 22.42857") } == 2)
            }
            assertTrue(!textResult.showPlotOutput)
            assertNull(textResult.errorMessage)
            assertNull(textResult.lastValueSummary)
            assertEquals(1, textResult.plots.size)
            assertEquals(2, textResult.console.lines().count { it.startsWith("[1] 22.42857") })
        }
    }

    @Test
    fun recreationKeepsTheRunningOperationAndCancellationLeavesSessionUsable() = isolatedSession {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var model: RStudioRuntime
            scenario.onActivity {
                model = it.runtime
                model.updateCode("draft <- 7L")
                model.runCode("while (TRUE) 1")
            }
            val operation = model.await { it.activeOperationId != null }.activeOperationId
            try {
                scenario.moveToState(Lifecycle.State.CREATED)
                assertEquals(operation, model.state.value.activeOperationId)
                scenario.moveToState(Lifecycle.State.RESUMED)
                scenario.recreate()
                scenario.onActivity {
                    assertSame(model, it.runtime)
                    val state = it.runtime.state.value
                    assertTrue(state.isRunning)
                    assertEquals(operation, state.activeOperationId)
                    assertEquals("draft <- 7L", state.code)
                }
            } finally {
                scenario.onActivity { it.runtime.cancel() }
            }
            val cancelled = model.await { !it.isRunning && it.console.contains("Cancelled current operation") }
            assertNull(cancelled.activeOperationId)
            assertEquals(OperationPhase.IDLE, cancelled.operationPhase)
            scenario.onActivity { it.runtime.runCurrentCode() }
            val result = model.await { !it.isRunning && it.environment.any { entry -> entry.name == "draft" } }
            assertNull(result.errorMessage)
        }
    }

    @Test
    fun freshModelRestoresBothUntitledDraftsAndHistoryWithoutReplayingCode() = isolatedSession {
        lateinit var original: RStudioRuntime
        lateinit var first: String
        lateinit var second: String
        val command = "mustNotReplay <- 17L"
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                original = it.runtime
                first = original.state.value.activeDocumentId
                original.updateCode("first <- 1")
                original.newScript()
                second = original.state.value.activeDocumentId
                original.evaluateConsole(command)
            }
            original.await { !it.isRunning && it.environment.any { entry -> entry.name == "mustNotReplay" } }
            // Stop immediately, inside the edit debounce window.
            scenario.onActivity { it.runtime.updateCode("second <- 2") }
            scenario.moveToState(Lifecycle.State.CREATED)
            val saved = preferences.getString("documents", null)
            assertTrue(saved?.contains("second <- 2") == true)
        }
        // A stale single-file draft must not replace either same-name tab.
        projects.saveRecovery("untitled.R", null, "old <- 0")
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var fresh: RStudioRuntime
            scenario.onActivity {
                fresh = it.runtime
                assertNotSame(original, fresh)
                val state = fresh.state.value
                assertEquals(second, state.activeDocumentId)
                assertEquals("second <- 2", state.code)
                assertTrue(state.isDirty)
                assertEquals("first <- 1", state.documents.single { tab -> tab.id == first }.code)
                assertEquals(listOf(command), state.consoleHistory)
                assertFalse(state.isRunning)
                assertNull(state.activeOperationId)
                fresh.runCode("afterRestart <- 1L")
            }
            val ready = fresh.await { !it.isRunning && it.environment.any { entry -> entry.name == "afterRestart" } }
            assertNull(ready.errorMessage)
            assertFalse(ready.environment.any { it.name == "mustNotReplay" })
        }
    }

    @Test
    fun transientExportWritesACopyWithoutRebindingOrCleaningTheDraft() = isolatedSession {
        val directory = File(context.cacheDir, "shared-plots").apply { mkdirs() }
        val output = File.createTempFile("copy-", ".R", directory)
        try {
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", output)
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                lateinit var model: RStudioRuntime
                scenario.onActivity {
                    model = it.runtime
                    model.updateCode("draft <- 42L")
                    model.saveScriptTo(uri)
                }
                val state = model.await { !it.isRunning }
                assertNull(state.errorMessage)
                assertEquals("draft <- 42L", output.readText())
                assertNull(state.currentDocumentUri)
                assertEquals("untitled.R", state.currentFileName)
                assertTrue(state.isDirty)
                assertTrue(state.console.contains("Exported a copy"))
            }
        } finally {
            output.delete()
        }
    }

    private val context: Context = ApplicationProvider.getApplicationContext()
    private val preferences = context.getSharedPreferences("r_workbench_session", Context.MODE_PRIVATE)
    private val projects = ProjectRepository(context)

    private fun isolatedSession(block: () -> Unit) {
        val saved = preferences.all
        val draft = projects.restoreRecovery()
        try {
            preferences.edit().clear().commit()
            projects.clearRecovery()
            block()
        } finally {
            val editor = preferences.edit().clear()
            saved.forEach { (name, value) ->
                when (value) {
                    is String -> editor.putString(name, value)
                    is Boolean -> editor.putBoolean(name, value)
                    is Int -> editor.putInt(name, value)
                    is Long -> editor.putLong(name, value)
                    is Float -> editor.putFloat(name, value)
                    is Set<*> -> editor.putStringSet(name, value.filterIsInstance<String>().toSet())
                }
            }
            editor.commit()
            if (draft != null) projects.saveRecovery(draft.name, draft.sourceUri, draft.code)
            else projects.clearRecovery()
        }
    }

    private fun RStudioRuntime.await(predicate: (RStudioUiState) -> Boolean): RStudioUiState =
        runBlocking { withTimeout(30_000) { state.first { predicate(it) } } }
}
