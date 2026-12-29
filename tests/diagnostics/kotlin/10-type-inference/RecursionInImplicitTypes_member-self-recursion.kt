//! verdict: kotlinc 2.4.20 reject h=b02ab8c73d685f02 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@4:18
//! tests: K10001 member-self-recursion
class C {
    fun size() = size()
            // ^^^^^^^^ K10001 member-self-recursion
}
