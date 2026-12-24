//! tests: K50001 shadowed-name
// ===== file: lib/Lib.kt =====
package lib

class Nested

class Box

class Given

fun plus() {}

fun helper() {}

fun shout() {}

val answer: Int = 42

val given: Int = 1

fun String.twice(): String = this + this

// ===== file: app/Use.kt =====
package app

import lib.Box
//~^ K50001
import lib.Given
//~^ K50001
import lib.Nested
//~^ K50001
import lib.answer
//~^ K50001
import lib.given
//~^ K50001
import lib.helper
//~^ K50001
import lib.plus
//~^ K50001
import lib.shout
//~^ K50001
import lib.twice
//~^ K50001

class Holder<Box>(val value: Box)

class Outer {
    class Nested

    val first: Nested? = null

    val answer = 1

    fun helper() {}

    fun use(): Int {
        helper()
        return answer
    }
}

class Speaker {
    fun shout() {}

    fun twice() {}
}

fun <Given> same(value: Given): Given = value

fun shadow(given: Int): Int {
    val plus = 1
    return plus + given
}

fun members(speaker: Speaker) {
    speaker.shout()
    speaker.twice()
}
