//! verdict: kotlinc 2.4.20 accept h=f21c5ed04bb08f7f
//! tests: K09009 crtp-self-reference
//! expect: none
interface Comparable2<T>

abstract class Node<T> : Comparable2<Node<T>>
