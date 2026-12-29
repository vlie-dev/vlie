//! verdict: kotlinc 2.4.20 accept h=08edf7ff8dd1d776
//! tests: K04002 internal-from-friend
//! expect: none
// ===== file: Lib.kt =====
// MODULE: lib
package lib
internal fun helper(): Int = 1
internal val setting: Int = 1
internal class Hidden
class Shown { internal fun inside(): Int = 1 }
// ===== file: Test.kt =====
// MODULE: test -> friend:lib
package test
import lib.*
fun use(shown: Shown): Int {
    val b = Hidden()
    return helper() + setting + shown.inside()
}
