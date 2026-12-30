//! verdict: kotlinc 2.4.20 accept h=f421a8558187a360
//! tests: K09009 ambient-wrapper-around-bare-self-reference
//! expect: none
open class A<T>
class B<T> : A<A<B<T>>>()
