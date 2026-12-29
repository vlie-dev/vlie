//! tests: K11003 failed-overload-navigation
//! verdict: kotlinc 2.4.20 reject h=cd47143a6fd562ba NONE_APPLICABLE@9:5 OVERLOAD_RESOLUTION_AMBIGUITY@10:5
class X
class Y
class Z
fun f(x: X?) {}
fun f(y: Y?) {}
fun g(z: Z, x: X) {
    f(z) //~ K11003
    f(null) //~ K06008
    f(x)
}
