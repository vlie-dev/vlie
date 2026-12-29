//! tests: K06004 overridden-function-property-shadows-super
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=37de048d9b755e25
package q

open class A {
    open val f: (String) -> Any = { it }
}

class B : A() {
    override val f: (Any) -> String = { it.toString() }

    fun use(): String = f("x")
}
