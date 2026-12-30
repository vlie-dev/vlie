//! verdict: kotlinc 2.4.21 reject h=fb2ac5baab24f053 NOTHING_TO_OVERRIDE@42:5 NOTHING_TO_OVERRIDE@43:5 NOTHING_TO_OVERRIDE@46:5
//! language-version: 2.0
//! api-version: 2.0
//! tests: K13003 nullable-compute
//! tests: K13003 nullable-merge
//! tests: K13003 readonly-remove
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe.rd
import java.util.function.*
import java.util.function.Function
import java.util.Comparator
abstract class SyncList<T> : MutableList<T> {
    override fun removeIf(filter: Predicate<in T>): Boolean = false
    override fun replaceAll(operator: UnaryOperator<T>) {}
    override fun sort(c: Comparator<in T>) {}
}
abstract class SyncSet<T> : MutableSet<T> {
    override fun removeIf(filter: Predicate<in T>): Boolean = false
}
abstract class SyncMap<K,V> : MutableMap<K,V>, MutableSet<MutableMap.MutableEntry<K,V>> {
    override fun compute(key: K, remappingFunction: BiFunction<in K, in V?, out V?>): V? = null
    override fun computeIfAbsent(key: K, mappingFunction: Function<in K, out V>): V = error("")
    override fun computeIfPresent(key: K, remappingFunction: BiFunction<in K, in V & Any, out V?>): V? = null
    override fun merge(key: K, value: V & Any, remappingFunction: BiFunction<in V & Any, in V & Any, out V?>): V? = null
    override fun putIfAbsent(key: K, value: V): V? = super.putIfAbsent(key, value)
    override fun replace(key: K, oldValue: V, newValue: V): Boolean = super.replace(key, oldValue, newValue)
    override fun replace(key: K, value: V): V? = super.replace(key, value)
    override fun replaceAll(function: BiFunction<in K, in V, out V>) {}
    override fun forEach(action: BiConsumer<in K, in V>) {}
    override fun forEach(action: Consumer<in MutableMap.MutableEntry<K,V>>?) {}
    override fun removeIf(filter: Predicate<in MutableMap.MutableEntry<K,V>>): Boolean = false
}
interface Bindable
fun Any.isBindable(): Boolean = when(this) {
    is Array<*> -> this.firstOrNull() is Bindable
    is List<*> -> this.firstOrNull() is Bindable
    else -> false
}
abstract class BadMap<K,V> : MutableMap<K,V> {
    override fun computeIfPresent(key: K, remappingFunction: BiFunction<in K, in V, out V?>): V? = null //~ K13003 nullable-compute
    override fun merge(key: K, value: V, remappingFunction: BiFunction<in V, in V, out V?>): V? = null //~ K13003 nullable-merge
}
abstract class Readonly<T> : List<T> {
    override fun removeIf(filter: Predicate<in T>): Boolean = false //~ K13003 readonly-remove
}
