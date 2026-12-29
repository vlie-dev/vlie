//! tests: K06008 low-priority-operator
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f559f1e36ab70421 ERROR_SUPPRESSION@4:36
@file:Suppress("INVISIBLE_MEMBER", "INVISIBLE_REFERENCE")

import kotlin.internal.LowPriorityInOverloadResolution

class EntityID<T : Any>(val value: T)
class Column<T>
class CompositeColumn<T>
abstract class Expression<T>
abstract class Query<T>

open class UpdateBuilder {
    @LowPriorityInOverloadResolution
    open operator fun <S> set(column: Column<S>, value: S) {}

    @JvmName("setWithEntityIdValue")
    operator fun <S : Any> set(column: Column<EntityID<S>>, value: S) {}

    @JvmName("setWithNullableEntityIdValue")
    operator fun <S : Any> set(column: Column<EntityID<S>?>, value: S?) {}

    open operator fun <T, S : T?, E : Expression<S>> set(column: Column<T>, value: E) {}

    open operator fun <S> set(column: Column<S>, value: Query<*>) {}

    open operator fun <S> set(column: CompositeColumn<S>, value: S) {}
}

fun clear(row: UpdateBuilder, user: Column<EntityID<Int>?>) {
    row[user] = null
}
