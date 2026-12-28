//! tests: K13003 no-such-member
//! verdict: kotlinc 2.4.20 reject h=cbe94dc084fcdc0c NOTHING_TO_OVERRIDE@9:5
open class Base {
    open fun present() {}
}

class Derived : Base() {
    override fun present() {}
    override fun absent() {}
              // ^^^^^^ K13003
}
