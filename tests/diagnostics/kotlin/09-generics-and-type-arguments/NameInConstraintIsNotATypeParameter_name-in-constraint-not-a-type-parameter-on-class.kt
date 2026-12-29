//! verdict: kotlinc 2.4.20 reject h=ccfe863c12d6def4 NAME_IN_CONSTRAINT_IS_NOT_A_TYPE_PARAMETER@3:20
//! tests: K09010 name-in-constraint-not-a-type-parameter-on-class
class Box<T> where Y : Number
                // ^ K09010
