//! verdict: kotlinc 2.4.20 reject h=0342efe47c188aa4 UPPER_BOUND_VIOLATED@28:18 UPPER_BOUND_VIOLATED@38:26
package example

interface Bound

interface Marker

open class Root

class Argument : Bound

class Other

class Leaf : Root(), Marker

open class Base<T : Bound> {
    interface Bound
}

open class Constrained<T : Root> where T : Marker {
    class Marker
}

class Good : Base<Argument>() {
    private class Argument
}

class Bad : Base<Other>() //~ K09006 upper-bound-in-header-scope

class Both<T : Bound> where T : Marker {
    private class Bound

    private class Marker
}

val accepted: Constrained<Leaf>? = null

val refused: Constrained<Root>? = null //~ K09006 where-bound-in-header-scope
