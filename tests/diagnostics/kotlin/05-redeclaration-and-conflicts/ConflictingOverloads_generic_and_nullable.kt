//! verdict: kotlinc 2.4.20 reject h=d7306049e45f6cd9 CONFLICTING_OVERLOADS@5:1 CONFLICTING_OVERLOADS@7:1 CONFLICTING_OVERLOADS@10:1 CONFLICTING_OVERLOADS@12:1
//! tests: K05003 binary-generic-signature
class Elem

fun g(xs: List<Elem>) {} //~ K05003 generic-and-nullable

fun g(ys: List<Elem>) {}
 // ^ K05003 generic-and-nullable

fun h(a: Elem?) {} //~ K05003 generic-and-nullable

fun h(b: Elem?) {}
 // ^ K05003 generic-and-nullable
