//! verdict: kotlinc 2.4.20 reject h=4a2bb0ef46e79a40 UNSAFE_INFIX_CALL@7:15
//! tests: K12008 on-nullable-var
infix fun Int.plusTwice(n: Int): Int = n

fun f(cond: Boolean, x: Int?) {
    var y: Int? = x
    val r = y plusTwice 2
         // ^ K12008
}
