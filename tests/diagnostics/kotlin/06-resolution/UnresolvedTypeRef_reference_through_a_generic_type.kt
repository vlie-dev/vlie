//! tests: K06001 reference-through-a-generic-type
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9fc3d97daca74795
abstract class Plain<T> { val key: Int = 1 }
abstract class Scope<A> {
    class Nested<T>(val key: T)
    abstract class Hidden<T> { val key: Int = 1 }
}
val a = Plain<String>::key
val b = Scope.Nested<String>::key
val c = Scope.Hidden<String>::key
val size = Array<Int>::size
