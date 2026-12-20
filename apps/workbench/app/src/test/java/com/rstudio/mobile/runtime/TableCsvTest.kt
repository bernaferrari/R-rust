package com.rstudio.mobile.runtime

import com.rport.uniffi.DataFramePage
import com.rport.uniffi.RMetadata
import com.rport.uniffi.RValue
import com.rport.uniffi.RValueKind
import java.io.BufferedWriter
import java.io.StringWriter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class TableCsvTest {
    @Test
    fun exportsRowsBeyondThePreviewAndTheFirstBatch() {
        val rows = (1..1001).map { it.toString() }
        val value = matrix(rows)
        val csv = write { writeSnapshotCsv(value) }
        assertEquals(listOf("V1") + rows, csv.trimEnd().lines())
        assertEquals(listOf("1001"), value.toDataTable(Int.MAX_VALUE, 1000)?.rows?.single())
    }

    @Test
    fun exportsAnonymousDataFramesEvenWithoutColumnNames() {
        val column = matrix((1..501).map { it.toString() })
        val frame = column.copy(
            kind = RValueKind.LIST,
            listValues = listOf(column, column),
            stringValues = emptyList(),
            metadata = RMetadata(null, null, listOf("data.frame"), null, emptyList()),
        )
        assertEquals(200, frame.toDataTable()?.rows?.size)
        val csv = write { writeSnapshotCsv(frame) }
        assertEquals(listOf("V1,V2") + (1..501).map { "$it,$it" }, csv.trimEnd().lines())
    }

    @Test
    fun quotesCommasQuotesAndBothLineSeparators() {
        val value = matrix(listOf("a,b", "a\"b", "a\rb", "a\nb", "λ"))
        assertEquals("V1\n\"a,b\"\n\"a\"\"b\"\n\"a\rb\"\n\"a\nb\"\nλ\n", write { writeSnapshotCsv(value) })
        assertEquals("V1\n", write { writeSnapshotCsv(matrix(emptyList())) })
    }

    @Test
    fun writesOneHeaderAndRejectsAnIncompleteNativePage() {
        val csv = write {
            writeDataFrameCsv { offset ->
                DataFramePage(matrix(listOf(offset.toString())), 2UL, offset)
            }
        }
        assertEquals("V1\n0\n1\n", csv)
        assertThrows(IllegalStateException::class.java) {
            write { writeDataFrameCsv { DataFramePage(matrix(emptyList()), 1UL, it) } }
        }
    }

    private fun write(block: BufferedWriter.() -> Unit): String {
        val text = StringWriter()
        text.buffered().use(block)
        return text.toString()
    }

    private fun matrix(rows: List<String>) = RValue(
        kind = RValueKind.STRING_VECTOR,
        logicalScalar = null,
        integerScalar = null,
        realScalar = null,
        logicalValues = emptyList(),
        integerValues = emptyList(),
        realValues = emptyList(),
        stringValues = rows,
        rawValues = byteArrayOf(),
        complexValues = emptyList(),
        listValues = emptyList(),
        typeName = "",
        error = "",
        metadata = RMetadata(null, listOf(rows.size, 1), null, null, emptyList()),
    )
}
