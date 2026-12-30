//! verdict: kotlinc 2.4.20 reject h=6ea9de651e29f32e NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER@3:19
//! tests: K09010 name-in-constraint-not-a-type-parameter-on-function
fun <T> f() where X : Number = Unit
               // ^ K09010
