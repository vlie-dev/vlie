//! verdict: kotlinc 2.4.20 reject h=13cb806a08e21778 ONLY_ONE_CLASS_BOUND_ALLOWED@6:42
//! tests: K09008 two-class-bounds-on-class-type-param
open class A
open class B

class Box<T : A>(val value: T) where T : B
       // ^ K09008
