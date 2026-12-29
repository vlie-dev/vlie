//! verdict: kotlinc 2.4.20 reject h=e3f0422da959e974 NO_COMPANION_OBJECT@10:18
//! tests: K06006 nested-class-via-type-name
//! tests: K06009 nested-type-value
//! at: K06009@10:18
class Outer {
    class Nested
}

fun use2(): Any {
    return Outer.Nested
}
