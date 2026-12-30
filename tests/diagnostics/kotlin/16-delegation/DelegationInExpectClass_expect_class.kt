//! verdict: kotlinc 2.5.0 reject h=72f4a43044f95926 NOT_A_MULTIPLATFORM_COMPILATION@7:1 IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS@7:23 UNRESOLVED_REFERENCE@7:32
//! tests: K16005 expect-class
interface Named {
    fun name(): String
}

expect class Holder : Named by delegate //~ K06004
                   // ^^^^^ K16005
