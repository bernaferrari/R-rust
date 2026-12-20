package com.rstudio.mobile.runtime

import com.rport.uniffi.DataFramePage
import com.rport.uniffi.RValue
import java.io.BufferedWriter

internal const val EXPORT_PAGE_SIZE = 500UL

// Anonymous evaluations own the complete value. The UI only holds a preview.
internal fun BufferedWriter.writeSnapshotCsv(value: RValue) {
    writePages { offset ->
        val table = value.toDataTable(maxRows = EXPORT_PAGE_SIZE.toInt(), startRow = offset.toInt())
            ?: error("The result is not a rectangular table")
        CsvPage(table, table.totalRows.toULong())
    }
}

// Keep the full row count for native pages, even when the UI count is capped.
internal fun BufferedWriter.writeDataFrameCsv(fetch: (ULong) -> DataFramePage) {
    writePages { offset ->
        val page = fetch(offset)
        check(page.offset == offset) { "Unexpected table page offset" }
        val table = page.value.toDataTable(maxRows = Int.MAX_VALUE)
            ?: error("The source is no longer a rectangular table")
        CsvPage(table, page.totalRows)
    }
}

private data class CsvPage(val table: DataTable, val totalRows: ULong)

private fun BufferedWriter.writePages(fetch: (ULong) -> CsvPage) {
    var page = fetch(0UL)
    val columns = page.table.columns
    val total = page.totalRows
    writeRow(columns)
    var offset = 0UL
    while (offset < total) {
        check(page.totalRows == total && page.table.columns == columns) { "Table changed during export" }
        val rows = page.table.rows
        check(rows.isNotEmpty() && rows.size.toULong() <= total - offset) { "Incomplete table export" }
        rows.forEach { writeRow(it) }
        offset += rows.size.toULong()
        if (offset < total) page = fetch(offset)
    }
}

private fun BufferedWriter.writeRow(values: List<String>) {
    write(values.joinToString(",") { value ->
        if (value.any { it == ',' || it == '"' || it == '\n' || it == '\r' }) {
            "\"${value.replace("\"", "\"\"")}\""
        } else {
            value
        }
    })
    newLine()
}
