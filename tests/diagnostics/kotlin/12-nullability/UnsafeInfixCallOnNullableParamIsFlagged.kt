infix fun Int.to2(n: Int): Int = n

fun f(x: Int?) = x to2 1
              // ^ K12008
