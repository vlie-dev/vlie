//! expect: none
open class A<T>
class B<T> : A<A<B<T>>>()
