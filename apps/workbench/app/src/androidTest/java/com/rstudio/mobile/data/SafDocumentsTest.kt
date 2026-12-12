package com.rstudio.mobile.data

import android.content.Context
import android.database.MatrixCursor
import android.net.Uri
import android.os.Bundle
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.core.content.FileProvider
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SafDocumentsTest {
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val root = DocumentsContract.buildTreeDocumentUri("example.documents", "primary:Analysis")
    private val parent = DocumentsContract.buildDocumentUriUsingTree(root, "primary:Analysis/src")

    @Test
    fun childrenUseTheOriginalTreeGrantAndProviderDocumentIds() {
        val id = "opaque:id/with spaces"
        val child = DocumentsContract.buildDocumentUriUsingTree(root, id)
        val items = readSafChildren(parent) { uri, columns ->
            assertEquals(DocumentsContract.buildChildDocumentsUriUsingTree(root, "primary:Analysis/src"), uri)
            MatrixCursor(columns).apply {
                addRow(arrayOf(id, "Plot.R", "text/x-r-source"))
                addRow(arrayOf("subdir", "data", Document.MIME_TYPE_DIR))
            }
        }
        assertEquals(listOf("Plot.R", "data"), items.map { it.name })
        assertFalse(items.first().isDirectory)
        assertTrue(items.last().isDirectory)
        assertEquals(child, items.first().uri)
        assertTrue(coversDocument(root, child))
        assertTrue(coversDocument(child, child))
        assertFalse(coversDocument(parent, child))
        assertFalse(coversDocument(DocumentsContract.buildTreeDocumentUri("example.documents", "primary:Analy"), child))
        assertFalse(coversDocument(DocumentsContract.buildTreeDocumentUri("other.documents", "primary:Analysis"), child))
        assertFalse(coversDocument(root, DocumentsContract.buildDocumentUri("example.documents", id)))
    }

    @Test
    fun failedOrIncompleteProviderQueriesKeepThePreviousMirror() {
        val mirror = File(context.cacheDir, "saf-mirror-${System.nanoTime()}")
        val previous = File(mirror, "saved.R")
        try {
            check(mirror.mkdirs())
            previous.writeText("saved")
            val incomplete = Bundle().apply { putBoolean(DocumentsContract.EXTRA_LOADING, true) }
            val error = Bundle().apply { putString(DocumentsContract.EXTRA_ERROR, "offline") }
            for (extras in listOf(null, incomplete, error)) {
                var cursor: MatrixCursor? = null
                val result = runCatching {
                    ProjectMirrorReconciler().rebuild(mirror, sequence {
                        readSafChildren(parent) { _, columns ->
                            extras?.let {
                                MatrixCursor(columns).also { rows ->
                                    rows.extras = it
                                    cursor = rows
                                }
                            }
                        }
                    })
                }
                assertTrue(result.exceptionOrNull() is IllegalStateException)
                assertTrue(cursor?.isClosed != false)
                assertEquals("saved", previous.readText())
            }
            assertTrue(readSafChildren(parent) { _, columns -> MatrixCursor(columns) }.isEmpty())
        } finally {
            mirror.deleteRecursively()
        }
    }

    @Test
    fun realResolverTruncatesAnExistingDocumentAndKeepsTheMirrorInSync() {
        val repository = ProjectRepository(context)
        val directory = File(context.cacheDir, "shared-plots").apply { mkdirs() }
        val source = File.createTempFile("resolver-", ".R", directory)
        val mirror = File.createTempFile("mirror-", ".R", context.cacheDir)
        try {
            val uri: Uri = FileProvider.getUriForFile(context, "${context.packageName}.files", source)
            val file = ProjectFile(uri.toString(), source.name, source.name, mirror.path, "text/plain", false, 0)
            source.writeText("a longer existing document")
            val revision = "π <- 1\n"
            repository.writeText(uri, mirror.path, revision, persistAccess = false)
            assertEquals(revision, repository.readText(file))
            assertEquals(revision, source.readText())
            assertEquals(revision, mirror.readText())
        } finally {
            source.delete()
            mirror.delete()
        }
    }
}
