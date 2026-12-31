//! verdict: kotlinc 2.5.0 reject h=c2f0752ed9329982 NO_ELSE_IN_WHEN@5:24
sealed interface Base
class Sub : Base

fun f(x: Base?): Int = when (x) { //~ K22006
    !is Base -> 0
    is Sub -> 1
}
