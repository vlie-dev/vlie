//! tests: K06008 package-overloads
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1f892864c965e032
// ===== file: a.kt =====
// The functions of one package form one overload set, whichever file declares
// them.
package p
fun show(x: Int): Int = x
val String.size2: Int get() = length
// ===== file: b.kt =====
package p
fun show(x: String): String = x
fun show(x: Int, y: Int): Int = x
val Int.twice: Int get() = this * 2
fun use() {
    val a: Int = show(1)
    val b: String = show("s")
    val c: Int = show(1, 2)
    val d: Int = "abc".size2
}
