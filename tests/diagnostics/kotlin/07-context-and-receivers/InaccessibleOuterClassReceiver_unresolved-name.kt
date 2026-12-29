//! verdict: kotlinc 2.4.20 reject h=6382434c78f59935 UNRESOLVED_REFERENCE@5:22
//! tests: K07004 unresolved-name
class Outer {
    class Nested {
        fun read() = missing //~ K06004
    }
}
