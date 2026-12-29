//! verdict: kotlinc 2.4.20 reject h=80b635c88e1fb489 NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER@3:34
//! tests: K09010 name-in-constraint-mixed-matched-and-unmatched
fun <T, U> f() where T : Number, Z : String = Unit
                              // ^ K09010
