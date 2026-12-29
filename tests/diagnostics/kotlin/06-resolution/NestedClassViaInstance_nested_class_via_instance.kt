//! verdict: kotlinc 2.4.20 reject h=694fe2dbf0da433d UNRESOLVED_REFERENCE@8:7
//! tests: K06006 nested-class-via-instance
class Outer {
    class Nested
}

fun use1(o: Outer) {
    o.Nested
 // ^^^^^^^^ K06006
}
