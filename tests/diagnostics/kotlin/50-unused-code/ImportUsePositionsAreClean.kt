//! tests: K50001 use-positions
//! expect: none
// ===== file: lib/Lib.kt =====
package lib

open class Base

interface Marker

class Receiver

class Bound

class Outer {
    class Inner
}

class Built(val value: Int = 0)

class Referred {
    fun member(): Int = 1
}

enum class Color { RED }

object Registry {
    val size: Int = 1
    fun lookup(): Int = 1
}

class Holder {
    companion object {
        fun create(): Holder = Holder()
    }
}

annotation class Tag

typealias Alias = Built

var counter: Int = 0

val action: () -> Int = { 1 }

val String.initial: Char get() = this[0]

infix fun Int.near(other: Int): Boolean = this == other

fun reference(): Int = 1

fun fallback(): Int = 1

// ===== file: app/Use.kt =====
package app

import java.util.ArrayList
import java.util.Collections.emptyList
import lib.Alias
import lib.Base
import lib.Bound
import lib.Built
import lib.Color.RED
import lib.Holder.Companion.create
import lib.Marker
import lib.Outer
import lib.Receiver
import lib.Referred
import lib.Registry
import lib.Registry.lookup
import lib.Tag
import lib.action
import lib.counter
import lib.fallback
import lib.initial
import lib.near
import lib.reference

@Tag
class Child : Base(), Marker

fun Receiver.first() {}

val Receiver.second: Int get() = 1

fun <T : Bound> bounded(value: T): T = value

fun nested(): Outer.Inner = Outer.Inner()

fun defaulted(value: Int = fallback()): Int = value

fun use(text: String?, any: Any): Int {
    val list = ArrayList<Int>()
    val none = emptyList<Int>()
    val alias: Alias = Alias()
    val built = Built(1)
    val color = RED
    val holder = create()
    val method = Referred::member
    val function = ::reference
    val literal = Referred::class
    val size = Registry.size + lookup()
    counter = 2
    counter += 1
    val ran = action()
    val letter = text?.initial
    val close = 1 near 2
    val checked = any is Marker
    return size + ran
}
