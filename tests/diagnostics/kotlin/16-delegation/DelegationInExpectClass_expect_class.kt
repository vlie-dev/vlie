//! verdict: kotlinc 2.4.20 reject h=72f4a43044f95926 NOT_A_MULTIPLATFORM_COMPILATION@6:1 IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS@6:23 UNRESOLVED_REFERENCE@6:32
//! tests: K16005 expect-class
interface Named {
    fun name(): String
}

expect class Holder : Named by delegate //~ K06004
                   // ^^^^^ K16005
