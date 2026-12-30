//! tests: K06004 local-class-scope-is-its-block
//! verdict: kotlinc 2.4.20 reject h=4f570e83c9bc901c UNRESOLVED_REFERENCE@18:5 UNRESOLVED_REFERENCE@29:5
// A local class is in scope from its declaration to the end of its block.
fun branches(b: Boolean, n: Int) {
    if (b) {
        class A(val x: Int)
        A(1).x
    } else {
        class A(val y: Int)
        A(1).y
    }
    when (n) {
        1 -> {
            class A(val z: Int)
            A(1).z
        }
    }
    A(1) //~ K06004
}
fun shadowed() {
    class A(val x: Int)
    run {
        class A(val y: Int)
        A(1).y
    }
    A(1).x
}
fun early() {
    A() //~ K06004
    class A
}
class Properties {
    private val first = run {
        class A(val x: Int)
        A(1).x
    }
    private val second = run {
        class A(val y: Int)
        A(1).y
    }
}
