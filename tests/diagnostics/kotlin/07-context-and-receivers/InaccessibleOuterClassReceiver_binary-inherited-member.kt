//! verdict: kotlinc 2.4.20 reject h=74e9d23b44a7e910 INACCESSIBLE_OUTER_CLASS_RECEIVER@5:23
//! tests: K07004 binary-inherited-member
class Outer : java.util.ArrayList<String>() {
    class Nested {
        fun empty() { clear() }
        //            ^^^^^ K07004
    }
}
