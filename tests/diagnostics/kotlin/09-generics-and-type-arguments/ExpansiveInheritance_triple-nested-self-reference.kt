//! verdict: kotlinc 2.4.20 reject h=69300e44995f9d73 EXPANSIVE_INHERITANCE@5:11
//! tests: K09017 triple-nested-self-reference
open class Base<T>

class Tri<T> : Base<Tri<Tri<Tri<T>>>>()
   // ^^^ K09017
