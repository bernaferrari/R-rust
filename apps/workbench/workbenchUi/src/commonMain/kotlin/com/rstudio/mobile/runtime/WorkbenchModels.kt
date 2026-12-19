package com.rstudio.mobile.runtime

data class PlotImage(
    val id: Long,
    val width: Int,
    val height: Int,
    val pngBytes: ByteArray,
)

data class EnvEntry(
    val name: String,
    val kind: String,
    val summary: String,
)

data class DataTable(
    val title: String,
    val columns: List<String>,
    val rows: List<List<String>>,
    val totalRows: Int,
    val rowOffset: Int = 0,
)

data class ScriptFile(
    val name: String,
    val path: String,
)

data class EditorDocument(
    val id: String,
    val name: String,
    val code: String,
    val sourceUri: String? = null,
    val localPath: String? = null,
    val isDirty: Boolean = false,
)

data class Diagnostic(
    val message: String,
    val line: Int? = null,
    val severity: String = "error",
)
