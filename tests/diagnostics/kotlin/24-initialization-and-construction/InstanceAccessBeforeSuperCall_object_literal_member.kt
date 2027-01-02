//! tests: K24005 object-literal-supertype
//! tests: K24005 object-literal-inherited
//! verdict: kotlinc 2.5.0 reject h=1c365bbf36495c08 INSTANCE_ACCESS_BEFORE_SUPER_CALL@10:50
open class Base(val input: Any)

interface Named {
    val name: String get() = ""
}

class Derived : Base(object : Named { val copy = label }) {
                                              // ^^^^^ K24005 object-literal-supertype
    val label = ""
}

class Inheriting : Base(object : Named { val copy = name }) {
    val name = ""
}
