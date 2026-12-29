//! verdict: kotlinc 2.4.20 reject h=432f8e4ef7c3c2cb EXPANSIVE_INHERITANCE@5:11
//! tests: K09017 doubled-self-reference-via-superclass
open class Base<T>

class Inv<T> : Base<Inv<Inv<T>>>()
   // ^^^ K09017
