//! verdict: kotlinc 2.4.20 accept h=2c40fc6d480fa03a
//! tests: K09017 identity-supertype-substitution
//! expect: none
open class Base<T>
class Derived<T> : Base<T>()
