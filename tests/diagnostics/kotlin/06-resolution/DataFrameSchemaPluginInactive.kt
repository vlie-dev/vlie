//! verdict: kotlinc 2.5.0 reject h=4130e983b5e1a240 UNRESOLVED_REFERENCE@34:29 UNRESOLVED_REFERENCE@35:20
//! tests: K06004 dataframe-plugin-inactive
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Annotations.kt =====
package org.jetbrains.kotlinx.dataframe.annotations
annotation class Refine
annotation class Interpretable(val interpreter: String)
// ===== file: Columns.kt =====
package org.jetbrains.kotlinx.dataframe.columns
interface BaseColumn<out T>
// ===== file: DataFrame.kt =====
package org.jetbrains.kotlinx.dataframe
import org.jetbrains.kotlinx.dataframe.columns.BaseColumn
interface DataColumn<out T> : BaseColumn<T>
interface ColumnsScope<S>
interface DataFrame<S>
// ===== file: Constructors.kt =====
package org.jetbrains.kotlinx.dataframe.api
import org.jetbrains.kotlinx.dataframe.*
import org.jetbrains.kotlinx.dataframe.columns.BaseColumn
@org.jetbrains.kotlinx.dataframe.annotations.Refine
@org.jetbrains.kotlinx.dataframe.annotations.Interpretable(interpreter = "DataFrameOfPairs")
fun dataFrameOf(vararg pairs: Pair<String, BaseColumn<*>>): DataFrame<Any?> = TODO()
fun <T> columnOf(vararg values: T): DataColumn<T> = TODO()
fun <S> DataFrame<S>.view(block: ColumnsScope<S>.() -> Unit) {}
// ===== file: Use.kt =====
package probe
import org.jetbrains.kotlinx.dataframe.api.*
fun sample() {
    val frame = dataFrameOf("xs" to columnOf(1.0))
    frame.view {
        val explicit = this.xs //~ K06004
        val bare = xs //~ K06004
    }
}
