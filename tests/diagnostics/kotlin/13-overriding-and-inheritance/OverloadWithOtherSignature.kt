//! tests: K13003 other-signature
//! verdict: kotlinc 2.4.20 reject h=405dfecb3914a411 NOTHING_TO_OVERRIDE@12:5 NOTHING_TO_OVERRIDE@17:5 ABSTRACT_MEMBER_NOT_IMPLEMENTED@21:1 NOTHING_TO_OVERRIDE@23:5 NOTHING_TO_OVERRIDE@34:5
open class Base {
    open fun f(x: Int) {}
}

interface Sink {
    fun put(value: String?)
}

class Other : Base() {
    override fun f(x: String) {}
    //           ^ K13003
}

class Arity : Base() {
    override fun f() {}
    //           ^ K13003
}

class Nullness : Sink {
//    ^^^^^^^^ K13005
    override fun put(value: String) {}
    //           ^^^ K13003
}

class Overloads : Base() {
    override fun f(x: Int) {}
    fun f(x: String) {}
    override fun equals(other: Any?): Boolean = false
}

class NotAny {
    override fun equals(other: String): Boolean = false
    //           ^^^^^^ K13003
}
