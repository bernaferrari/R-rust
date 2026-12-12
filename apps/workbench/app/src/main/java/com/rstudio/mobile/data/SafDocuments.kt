package com.rstudio.mobile.data

import android.database.Cursor
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document

/** A provider still checks whether this document belongs to the granted tree on open. */
internal fun coversDocument(grant: Uri, document: Uri): Boolean {
    if (grant == document) return true
    val authority = document.authority ?: return false
    if (document.scheme != "content" || !DocumentsContract.isTreeUri(document)) return false
    val segments = document.pathSegments
    if (segments.size != 4 || segments[2] != "document") return false
    return grant == DocumentsContract.buildTreeDocumentUri(
        authority,
        DocumentsContract.getTreeDocumentId(document),
    )
}

internal data class SafChild(val uri: Uri, val name: String, val mimeType: String) {
    val isDirectory: Boolean get() = mimeType == Document.MIME_TYPE_DIR
}

/**
 * DocumentFile.listFiles() turns query failures into empty or partial lists.
 * Never publish such a list as a complete replacement for a working mirror.
 * Close each cursor before yielding files, even if the mirror aborts early.
 */
internal fun readSafChildren(
    parent: Uri,
    query: (Uri, Array<String>) -> Cursor?,
): List<SafChild> {
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(
        parent,
        DocumentsContract.getDocumentId(parent),
    )
    val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
    val limit = ProjectMirrorLimits().maxEntries
    return checkNotNull(query(children, columns)) { "Could not list the project folder" }.use { cursor ->
        val extras = cursor.extras
        check(!extras.getBoolean(DocumentsContract.EXTRA_LOADING)) { "The project folder is still loading" }
        check(extras.getString(DocumentsContract.EXTRA_ERROR) == null) { "Could not load the project folder" }
        val id = cursor.getColumnIndexOrThrow(Document.COLUMN_DOCUMENT_ID)
        val name = cursor.getColumnIndexOrThrow(Document.COLUMN_DISPLAY_NAME)
        val type = cursor.getColumnIndexOrThrow(Document.COLUMN_MIME_TYPE)
        buildList {
            while (cursor.moveToNext()) {
                require(size < limit) { "This project contains more than $limit entries" }
                val childId = checkNotNull(cursor.getString(id)) { "Missing project document ID" }
                add(SafChild(
                    DocumentsContract.buildDocumentUriUsingTree(parent, childId),
                    checkNotNull(cursor.getString(name)) { "Missing project document name" },
                    checkNotNull(cursor.getString(type)) { "Missing project document type" },
                ))
            }
        }
    }
}
