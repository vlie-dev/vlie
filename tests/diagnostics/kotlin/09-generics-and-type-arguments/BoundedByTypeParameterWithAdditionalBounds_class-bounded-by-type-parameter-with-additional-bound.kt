//! verdict: kotlinc 2.4.20 reject h=dd0837a939eadb5b BOUNDS_NOT_ALLOWED_IF_BOUNDED_BY_TYPE_PARAMETER@5:45
//! tests: K09011 class-bounded-by-type-parameter-with-additional-bound
open class A

class Box<T, U : T>(val value: U) where U : A
          // ^ K09011
