//! tests: K13004 final-member
//! verdict: kotlinc 2.4.20 reject h=c1ccaa6be80af623 OVERRIDING_FINAL_MEMBER@8:5
open class Base {
    fun sealed() {}
}

class Derived : Base() {
    override fun sealed() {}
              // ^^^^^^ K13004
}
