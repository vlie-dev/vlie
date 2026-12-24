//! tests: K50001 name-spelled
//! tests: K50001 import-used-in-comment
//! tests: K50001 on-demand-import
//! expect: none
// ===== file: lib/Lib.kt =====
package lib

class Helper

class Linked

fun helper() {}

val answer: Int = 42

fun String.shout(): String = this + "!"

fun `fall back`() {}

// ===== file: other/Other.kt =====
package other

class Unused

// ===== file: app/Use.kt =====
package app

import lib.Helper
import lib.Linked
import lib.answer
import lib.helper as renamed
import lib.shout
import lib.`fall back`
import other.*

/** Reads [Linked]. */
fun use(h: Helper): String {
    renamed()
    `fall back`()
    return "$answer".shout()
}
