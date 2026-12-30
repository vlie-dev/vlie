//! tests: K09003 wrong-outer-arity
class Outer<out T : Number> {
    class Nested<U>
    inner class Inner<U>
}

fun wrongOuterArity(x: Outer<Int, String>.Nested<Int>) {} //~ K09003
fun wrongInnerArity(x: Outer<Int>.Inner<Int, String>) {} //~ K09002
fun validInner(x: Outer<Int>.Inner<String>) {}
