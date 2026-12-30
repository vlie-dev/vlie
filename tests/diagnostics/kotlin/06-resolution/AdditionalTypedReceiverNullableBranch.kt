//! verdict: kotlinc 2.5.0 accept h=c212306bd342af50 USELESS_IS_CHECK@23:13 REDUNDANT_ELSE_IN_WHEN@24:13
//! at: K46001@16:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Rows.java =====
package library;
public interface Rows<T> { java.util.List<T> take(int count); }
// ===== file: Use.kt =====
package probe
import library.Rows
import java.io.Serializable
class Table { fun tr(block: Table.() -> Unit) = block(); fun td(block: Table.() -> Unit) = block() }
fun table(block: Table.() -> Unit) = Table().block()
fun <T> Rows<T>.html() = table {
    val tmpRows = take(10).toList()
    val rows = tmpRows.take(5)
    for (row in rows) tr { td {
        val text = when (row) {
            is ByteArray -> row.joinToString()
            is Array<*> -> row.iterator().asSequence().toList().toString()
            is Serializable -> row.toString()
            is Any? -> row.toString()
            else -> row.toString()
        }
        val length: Int = text.length
    } }
}
