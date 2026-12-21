infix fun Int.plusTwice(n: Int): Int = n

fun f(cond: Boolean, x: Int?) {
    var y: Int? = x
    val r = y plusTwice 2
         // ^ K12008
}
