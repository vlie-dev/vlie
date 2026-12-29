//! verdict: kotlinc 2.4.20 reject h=b6222ad047d09f68 CONFLICTING_OVERLOADS@4:1 CONFLICTING_OVERLOADS@6:1
class Box

fun f(x: Box) {} //~ K05003 same-params

fun f(y: Box) {}
 // ^ K05003 same-params
