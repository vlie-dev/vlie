//! expect: none
class Outer {
    class Nested
}

fun use2(): Any {
    return Outer.Nested
}
