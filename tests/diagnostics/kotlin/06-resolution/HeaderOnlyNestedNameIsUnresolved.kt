//! verdict: kotlinc 2.4.20 reject h=86d644afddd5a824 UNRESOLVED_REFERENCE@4:20 UNRESOLVED_REFERENCE@10:19 UNRESOLVED_REFERENCE@23:17
package example

class Implements : Nested { //~ K06001 nested-only-supertype
    interface Nested

    val body: Nested? = null
}

class Bounded<T : Limit> { //~ K06001 nested-only-bound
    interface Limit

    val body: Limit? = null
}

open class Parent {
    companion object {
        class Shared
    }
}

class Child : Parent() {
    val shared: Shared? = null //~ K06001 superclass-companion-class
}
