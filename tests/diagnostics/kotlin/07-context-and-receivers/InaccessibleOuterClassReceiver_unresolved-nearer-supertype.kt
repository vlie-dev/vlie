//! verdict: kotlinc 2.4.20 reject h=bb1bc7410cbadc18 UNRESOLVED_REFERENCE@5:20 INACCESSIBLE_OUTER_CLASS_RECEIVER@7:22
//! tests: K07004 unresolved-nearer-supertype
class Outer {
    val value = 1
    class Nested : Missing() {
    //             ^^^^^^^ K06001
        fun read() = value //~ K07004
    }
}
