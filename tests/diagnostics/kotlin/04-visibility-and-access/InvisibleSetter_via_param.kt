//! verdict: kotlinc 2.4.20 reject h=1b7313282a24eeb6 INVISIBLE_SETTER@9:7
//! tests: K04003 via-param
class A {
    var count: Int = 0
        private set
}

fun bump(a: A) {
    a.count = 1
   // ^^^^^ K04003
}
