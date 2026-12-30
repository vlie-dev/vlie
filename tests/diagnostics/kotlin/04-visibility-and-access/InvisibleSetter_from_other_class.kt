//! verdict: kotlinc 2.5.0 reject h=addf26cd0429e8a7 INVISIBLE_SETTER@10:11
//! tests: K04003 from-other-class
class A {
    var count: Int = 0
        private set
}

class B {
    fun bump(a: A) {
        a.count = 2
       // ^^^^^ K04003
    }
}
