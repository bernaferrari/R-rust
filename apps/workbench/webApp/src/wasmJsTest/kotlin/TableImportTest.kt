import kotlin.test.Test
import kotlin.test.assertEquals

class TableImportTest {
    @Test
    fun tabSeparatorSurvivesRStringQuoting() {
        assertEquals(
            "`data_2026_sales` <- read.csv(text = \"a\tb\\n1\t2\", stringsAsFactors = FALSE, sep = \"\t\")\n`data_2026_sales`",
            tableImport("2026 sales.TSV", "a\tb\n1\t2"),
        )
    }

    @Test
    fun quotesCellContentsAndReservedNames() {
        assertEquals(
            "`if` <- read.csv(text = \"a,b\\n1,\\\"two\\\"\", stringsAsFactors = FALSE, sep = \",\")\n`if`",
            tableImport("if.csv", "a,b\n1,\"two\""),
        )
    }
}
