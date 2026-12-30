//! verdict: kotlinc 2.5.0 accept h=49d20308d9a1b8aa PARAMETER_NAME_CHANGED_ON_OVERRIDE@35:22
//! at: K46001@47:16 K46001@52:24 K46001@52:24
//! tests: K08001 annotation-array-elements
//! tests: K06004 java-annotation-element-property
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/LongSet.java =====
package library;
public interface LongSet extends java.util.Set<Long> { boolean add(long key); }
// ===== file: library/Spin.java =====
package library;
public class Spin<T> { public T alloc() { return null; } }
// ===== file: library/ByteSpin.java =====
package library;
public class ByteSpin extends Spin<byte[]> {}
// ===== file: library/Location.java =====
package library;
public enum Location { A, B }
// ===== file: Use.kt =====
package probe
import library.LongSet
import library.ByteSpin
import library.Location
import java.time.ZoneOffset.UTC
import java.util.Properties
import kotlin.math.min

abstract class BaseMap<V> : java.util.AbstractMap<Long, V>() {
    fun rehash() { val entries: Iterator<Map.Entry<Long, V>> = entries.iterator() }
}
private fun Properties.toPairs(): List<Pair<Any, Any>> = entries.map { it.key to it.value }
class PackedSet(source: Collection<Long>? = null) : java.util.AbstractSet<Long>(), LongSet {
    init { source?.forEach { add(it) } }
    override fun add(key: Long): Boolean = true
    override fun iterator(): MutableIterator<Long> = TODO()
    override val size: Int get() = 0
}
abstract class LongMap : java.util.AbstractMap<Long, Long>()
fun bitwise(map: LongMap): Long {
    var sum = 0L
    map.forEach { entry -> sum += (entry.key shl 2) and entry.value }
    return sum
}
fun testIo(a: ByteSpin, sourceLen: Long, totalRead: Long): Int {
    val buffer = a.alloc()
    return min(buffer.size.toLong(), sourceLen - totalRead).toInt()
}
annotation class Dir(val locations: Array<Location> = [Location.A, Location.B])
fun month(): java.time.Month = java.time.Month.entries.random()
val AssertionError.shortMessage: String? get() = message?.trim()
fun offset(): String = UTC.id
fun annotationValue(a: java.lang.annotation.Repeatable): kotlin.reflect.KClass<*> = a.value
