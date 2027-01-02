//! tests: K13006 abstract-superclass-member
//! tests: K13006 left-to-subclass
//! tests: K13006 enum-class
//! verdict: kotlinc 2.5.0 reject h=b24cc589ce8171a3 MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED@17:1
abstract class Base {
    abstract fun take()
}

interface Left {
    fun take() {}
}

interface Right {
    fun take() {}
}

class Concrete : Base(), Left, Right
   // ^^^^^^^^ K13006 abstract-superclass-member

abstract class Partial : Base(), Left, Right

enum class Kind : Left, Right { ONLY }
