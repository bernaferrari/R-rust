package com.rstudio.mobile.runtime

import com.rstudio.mobile.data.ProjectFile
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EditorStateTransitionsTest {
    @Test
    fun newScriptsAvoidBothOpenAndRecentlySavedNames() {
        assertEquals("untitled.R", nextScriptName(emptyList()))
        assertEquals("untitled-3.R", nextScriptName(listOf("untitled.R", "untitled-2.R", "untitled-4.R")))
    }

    private val first = EditorDocument("a", "a.R", "a <- 1", "content://a", "/a.R")
    private val second = EditorDocument("b", "b.R", "b <- 1", "content://b", "/b.R")

    @Test
    fun sessionResetReselectsMirrorAndClosingProjectRestoresAppRootWithoutLosingDrafts() {
        val active = RStudioUiState(
            projectName = "Example",
            projectTreeUri = "content://example",
            projectRoot = "/files/projects/example",
            projectFiles = listOf(ProjectFile("content://a", "a.R", "a.R", "/a.R", null, false, 1)),
            documents = listOf(first.copy(isDirty = true), second),
            activeDocumentId = first.id,
            isDirty = true,
        )
        assertEquals("base::setwd(\"/files/projects/example\")", projectDirectoryCommand(active.projectRoot, "/files"))
        val closed = active.withoutProject()
        assertEquals("base::setwd(\"/files\")", projectDirectoryCommand(closed.projectRoot, "/files"))
        assertNull(closed.projectName)
        assertNull(closed.projectTreeUri)
        assertNull(closed.projectRoot)
        assertTrue(closed.projectFiles.isEmpty())
        assertEquals(active.documents, closed.documents)
        assertEquals(first.id, closed.activeDocumentId)
        assertTrue(closed.isDirty)
    }

    @Test
    fun invalidPersistedActiveIdFallsBackConsistently() {
        val restored = restoredEditorState(listOf(first, second), "missing", listOf("x"), null)

        assertEquals("a", restored.activeDocumentId)
        assertEquals("a.R", restored.currentFileName)
        assertEquals("a <- 1", restored.code)
        assertEquals(listOf("x"), restored.consoleHistory)
    }

    @Test
    fun matchingRecoveryUpdatesOnlyItsDocument() {
        val restored = restoredEditorState(
            listOf(first, second),
            "a",
            emptyList(),
            RecoveryDraft("b.R", "content://b", "b <- 2"),
        )

        assertEquals(2, restored.documents.size)
        assertEquals("a <- 1", restored.documents.first { it.id == "a" }.code)
        assertEquals("b <- 2", restored.documents.first { it.id == "b" }.code)
        assertEquals("b", restored.activeDocumentId)
        assertTrue(restored.isDirty)
    }

    @Test
    fun unmatchedRecoveryAddsDocumentAndPreservesTabs() {
        val restored = restoredEditorState(
            listOf(first, second),
            "a",
            emptyList(),
            RecoveryDraft("draft.R", null, "draft <- TRUE"),
        )

        assertEquals(3, restored.documents.size)
        assertTrue(restored.documents.any { it.id == "a" })
        assertTrue(restored.documents.any { it.id == "b" })
        assertEquals("draft <- TRUE", restored.code)
        assertTrue(restored.activeDocumentId.startsWith("recovery-draft.R"))
    }

    @Test
    fun ambiguousLegacyRecoveryCannotOverwriteAnUntitledDraft() {
        val tabs = listOf(
            EditorDocument("a", "untitled.R", "one", isDirty = true),
            EditorDocument("b", "untitled.R", "two", isDirty = true),
        )
        val existing = restoredEditorState(tabs, "a", emptyList(), RecoveryDraft("untitled.R", null, "two"))
        assertEquals(tabs, existing.documents)
        assertEquals("a", existing.activeDocumentId)
        val distinct = restoredEditorState(tabs, "a", emptyList(), RecoveryDraft("untitled.R", null, "three"))
        assertEquals(listOf("one", "two", "three"), distinct.documents.map { it.code })
        assertEquals("three", distinct.code)
        assertTrue(distinct.isDirty)
    }

    @Test
    fun openingProjectDocumentMakesSubsequentEditTargetIt() {
        val opened = state(active = "a").openEditorDocument(second, "Opened b.R")
        val edited = opened.editActiveDocument("b <- 2")

        assertEquals("b", edited.activeDocumentId)
        assertEquals("a <- 1", edited.documents.first { it.id == "a" }.code)
        assertEquals("b <- 2", edited.documents.first { it.id == "b" }.code)
        assertTrue(edited.documents.first { it.id == "b" }.isDirty)
    }

    @Test
    fun onlyAnExplicitLoadRestartsTheEditingBufferForTheSameDocument() {
        val opened = state(active = "a").openEditorDocument(first, "Opened")
        val edited = opened.editActiveDocument("new text")
        assertEquals(opened.editorLoad, edited.editorLoad)
        val reloaded = edited.openEditorDocument(first, "Reloaded")
        assertEquals(edited.editorLoad + 1, reloaded.editorLoad)
        assertEquals(first.code, reloaded.code)
    }

    @Test
    fun unchangedSaveMarksTargetClean() {
        val dirty = state(active = "a").editActiveDocument("a <- 2")
        val snapshot = dirty.activeSaveSnapshot()
        val completed = dirty.completeDocumentSave(snapshot)

        assertFalse(completed.isDirty)
        assertFalse(completed.documents.first { it.id == "a" }.isDirty)
    }

    @Test
    fun editDuringSaveRemainsDirty() {
        val dirty = state(active = "a").editActiveDocument("a <- 2")
        val snapshot = dirty.activeSaveSnapshot()
        val newer = dirty.editActiveDocument("a <- 3")
        val completed = newer.completeDocumentSave(snapshot)

        assertEquals("a <- 3", completed.code)
        assertTrue(completed.isDirty)
        assertTrue(completed.documents.first { it.id == "a" }.isDirty)
    }

    @Test
    fun tabSwitchDuringSaveDoesNotMutateActiveTab() {
        val dirty = state(active = "a").editActiveDocument("a <- 2")
        val snapshot = dirty.activeSaveSnapshot()
        val switched = dirty.openEditorDocument(second, "Opened b.R")
        val completed = switched.completeDocumentSave(snapshot)

        assertEquals("b", completed.activeDocumentId)
        assertEquals("b <- 1", completed.code)
        assertEquals("b.R", completed.currentFileName)
        assertFalse(completed.documents.first { it.id == "a" }.isDirty)
    }

    @Test
    fun saveAsMetadataAppliesOnlyToTargetDocument() {
        val dirty = state(active = "a").editActiveDocument("a <- 2")
        val snapshot = dirty.activeSaveSnapshot()
        val switched = dirty.openEditorDocument(second, "Opened b.R")
        val completed = switched.completeDocumentSave(
            snapshot,
            savedName = "renamed.R",
            savedSourceUri = "content://renamed",
            savedLocalPath = null,
        )

        val saved = completed.documents.first { it.id == "a" }
        assertEquals("renamed.R", saved.name)
        assertEquals("content://renamed", saved.sourceUri)
        assertNull(saved.localPath)
        assertEquals("b.R", completed.currentFileName)
        assertEquals("content://b", completed.currentDocumentUri)
    }

    @Test
    fun snapshotCurrentCheckRejectsNewerRevision() {
        val dirty = state(active = "a").editActiveDocument("a <- 2")
        val snapshot = dirty.activeSaveSnapshot()

        assertTrue(dirty.isCurrent(snapshot))
        assertFalse(dirty.editActiveDocument("a <- 3").isCurrent(snapshot))
        assertFalse(dirty.openEditorDocument(second, "Opened b.R").canClearRecovery(snapshot))
    }

    @Test
    fun deniedProjectRestoreDoesNotCompleteAnUnrelatedEvaluation() {
        val idle = state(active = "a")
        val running = idle.copy(
            isRunning = true,
            activeOperationId = 41uL,
            operationPhase = OperationPhase.RUNNING,
            status = "Running…",
        )
        assertEquals(running, running.projectRestoreFailed("revoked"))
        assertEquals("revoked", idle.projectRestoreFailed("revoked").errorMessage)
    }

    @Test
    fun projectReconciliationUpdatesRenamedOpenDocumentByStableUri() {
        val state = state(active = "b")
        val renamed = ProjectFile(
            uri = "content://b",
            name = "renamed.R",
            relativePath = "renamed.R",
            localPath = "/mirror/renamed.R",
            mimeType = "text/plain",
            isDirectory = false,
            size = 6,
        )

        val reconciled = state.reconcileProjectDocuments(listOf(renamed))

        assertEquals("b", reconciled.activeDocumentId)
        assertEquals("renamed.R", reconciled.currentFileName)
        assertEquals("/mirror/renamed.R", reconciled.currentScriptPath)
        assertEquals("b <- 1", reconciled.code)
    }

    private fun state(active: String): RStudioUiState =
        restoredEditorState(listOf(first, second), active, emptyList(), null)
}
