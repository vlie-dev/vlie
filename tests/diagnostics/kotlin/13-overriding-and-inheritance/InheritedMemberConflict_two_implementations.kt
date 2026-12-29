//! tests: K13006 two-implementations
//! verdict: kotlinc 2.4.20 reject h=b8d4b6fdcc1fc621 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@27:1
interface Named {
    val name: String
}

open class Base {
    open val name: String = "base"
}

class Implemented : Base(), Named

interface First {
    val size: Int
}

interface Second {
    val size: Int
}

interface Both : First, Second

interface WithDefault {
    val name: String get() = "default"
}

class Conflict : Base(), WithDefault //~ K13006 two-implementations
