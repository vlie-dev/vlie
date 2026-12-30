//! verdict: kotlinc 2.4.20 reject h=b748e3cb0cbf82c7 UNSAFE_CALLABLE_REFERENCE@3:24
//! tests: K12011 on-nullable-param
fun f(s: String?) = s::length
                 // ^ K12011
