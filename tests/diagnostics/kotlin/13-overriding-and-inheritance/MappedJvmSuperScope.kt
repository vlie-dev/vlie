//! verdict: kotlinc 2.5.0 reject h=a71899d9ec3eff25 UNRESOLVED_REFERENCE@43:34 UNRESOLVED_REFERENCE@44:40 NOTHING_TO_OVERRIDE@47:5 NOTHING_TO_OVERRIDE@48:5 NOTHING_TO_OVERRIDE@49:5 NOTHING_TO_OVERRIDE@53:5 NOTHING_TO_OVERRIDE@54:5 NOTHING_TO_OVERRIDE@58:5 NOTHING_TO_OVERRIDE@59:5 NOTHING_TO_OVERRIDE@60:5 NOTHING_TO_OVERRIDE@64:5 NOTHING_TO_OVERRIDE@65:5 NOTHING_TO_OVERRIDE@69:5 NOTHING_TO_OVERRIDE@73:5
//! tests: K13003 mapped-jvm-super-signatures
//! tests: K06004 mapped-jvm-super-only-members
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe.mapped

import java.util.Comparator
import java.util.function.IntFunction
import java.util.function.Predicate

abstract class ReadList<T> : List<T> {
    override fun reversed(): List<T> = super.reversed() //~ K46001
    override fun getFirst(): T = super.getFirst()
    override fun getLast(): T = super.getLast()
}

abstract class WriteList<T> : MutableList<T> {
    override fun reversed(): MutableList<T> = super.reversed() //~ K46001
    override fun getFirst(): T = super.getFirst()
    override fun getLast(): T = super.getLast()
    override fun sort(c: Comparator<in T>?) { super.sort(c) }
}

abstract class ReadCollection<E> : Collection<E> {
    override fun <T> toArray(generator: IntFunction<Array<T>>): Array<T> =
        super.toArray(generator) //~ K46001
    fun strings(): Array<String> = super.toArray { n -> Array(n) { "" } } //~ K46001
}

abstract class WriteCollection<E> : MutableCollection<E> {
    override fun <T> toArray(generator: IntFunction<Array<T>>): Array<T> =
        super.toArray(generator) //~ K46001
}

abstract class Text : CharSequence {
    override fun isEmpty(): Boolean = super.isEmpty()
}

fun reversed(xs: List<String>): List<String> = xs.reversed()
fun empty(text: CharSequence): Boolean = text.isEmpty()
fun first(xs: List<String>) = xs.getFirst() //~ K06004 mapped-jvm-super-only-members
fun last(xs: MutableList<String>) = xs.getLast() //~ K06004 mapped-jvm-super-only-members

abstract class Dropped<E> : Collection<E> {
    override fun toArray(): Array<Any?> = emptyArray() //~ K13003 mapped-jvm-super-signatures
    override fun <T> toArray(a: Array<T>): Array<T> = a //~ K13003 mapped-jvm-super-signatures
    override fun removeIf(f: Predicate<in E>): Boolean = false //~ K13003 mapped-jvm-super-signatures
}

abstract class Renamed : CharSequence {
    override fun charAt(index: Int): Char = 'x' //~ K13003 mapped-jvm-super-signatures
    override fun length(): Int = 0 //~ K13003 mapped-jvm-super-signatures
}

abstract class DroppedList<E> : List<E> {
    override fun toArray(): Array<Any?> = emptyArray() //~ K13003 mapped-jvm-super-signatures
    override fun <T> toArray(a: Array<T>): Array<T> = a //~ K13003 mapped-jvm-super-signatures
    override fun add(e: E): Boolean = false //~ K13003 mapped-jvm-super-signatures
}

abstract class DroppedSet<E> : Set<E> {
    override fun toArray(): Array<Any?> = emptyArray() //~ K13003 mapped-jvm-super-signatures
    override fun <T> toArray(a: Array<T>): Array<T> = a //~ K13003 mapped-jvm-super-signatures
}

interface DroppedAnnotation : Annotation {
    override fun annotationType(): Class<out Annotation> //~ K13003 mapped-jvm-super-signatures
}

abstract class ReadEntry<K, V> : Map.Entry<K, V> {
    override fun setValue(value: V): V = value //~ K13003 mapped-jvm-super-signatures
}

abstract class WriteEntry<K, V> : MutableMap.MutableEntry<K, V> {
    override fun setValue(value: V): V = value
}
