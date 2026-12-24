//! tests: K50001 named-import-unused
// ===== file: lib/Lib.kt =====
package lib

class Helper

class V(val x: Int)

fun helper() {}

val answer: Int = 42

operator fun V.plus(o: V): V = V(x + o.x)

// ===== file: app/Use.kt =====
package app

import kotlin.text.Regex
//~^ K50001
import lib.Helper
//~^ K50001
import lib.answer
//~^ K50001
import lib.helper as unused
//~^ K50001
import lib.plus
//~^ K50001

// The sum is the built-in one of `Int`, which no import provides.
fun sum(a: Int): Int = a + 1
