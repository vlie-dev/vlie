//! tests: K50001 shadowed-in-one-scope
//! expect: none
// ===== file: lib/Lib.kt =====
package lib

class Nested

fun helper() {}

val answer: Int = 42

class Box

fun given() {}

fun shout() {}

// ===== file: app/Use.kt =====
package app

import lib.Box
import lib.Nested
import lib.answer
import lib.given
import lib.helper
import lib.shout

class Outer {
    class Nested

    val answer = 1

    fun helper() {}

    fun use(): Int {
        helper()
        return answer
    }
}

val outside: Nested? = null

fun use(): Int {
    helper()
    shout()
    return answer
}

class Holder<Box> {
    class Other(val box: Box)
}

fun calls() {
    val given = 1
    given()
}
