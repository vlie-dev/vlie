//! verdict: kotlinc 2.5.0 accept h=9d6cac4c6713da04
//! language-version: 2.4
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KProperty

interface ColumnsResolver<out T>
interface ColumnSet<out T> : ColumnsResolver<T>
interface ColumnAccessor<out T> : ColumnsResolver<T>
interface JoinSelection {
    infix fun <T> ColumnsResolver<T>.and(other: ColumnsResolver<T>): ColumnSet<T> = TODO()
    infix fun <T> ColumnsResolver<T>.and(other: KProperty<T>): ColumnSet<T> = TODO()
    infix fun <T> ColumnsResolver<T>.and(other: () -> ColumnsResolver<T>): ColumnSet<T> = TODO()
    infix fun <T> KProperty<T>.and(other: ColumnsResolver<T>): ColumnSet<T> = TODO()
}
interface Selection<T> : JoinSelection
typealias Selector<T, R> = Selection<T>.(Selection<T>) -> ColumnsResolver<R>
interface Frame<T>
interface Group<T, G>
class FrameBuilder<T> {
    fun <C> columns(selector: Selector<T, C>): List<C> = TODO()
    fun <C> columns(vararg names: String): List<Any?> = TODO()
}
class GroupBuilder<T, G> { fun createLayer(block: () -> Unit) {} }
fun <T> Frame<T>.groupBy(vararg names: String): Group<T, T> = TODO()
fun <T, C> Frame<T>.groupBy(selector: Selector<T, C>): Group<T, T> = TODO()
fun <T, G> Group<T, G>.mean(selector: Selector<G, Number?>): Frame<T> = TODO()
fun <T> plot(frame: Frame<T>, block: FrameBuilder<T>.() -> Unit) {}
fun <T, G> plot(grouped: Group<T, G>, block: GroupBuilder<T, G>.() -> Unit) {}
fun <T> select(builder: FrameBuilder<T>, frame: Frame<T>, name: ColumnAccessor<String>, age: ColumnAccessor<Int>) {
    builder.columns { name and age }
    frame.groupBy { name and age }.mean { age }
    plot(frame.groupBy("name", "age")) { createLayer {} }
}
