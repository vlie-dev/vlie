//! verdict: kotlinc 2.4.20 reject h=1107cf019fb725ad TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@10:23 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:22 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@16:22 IMPLICIT_NOTHING_RETURN_TYPE@23:13 INITIALIZER_TYPE_MISMATCH@32:22
//! tests: K10001 object-mutual-recursion
//! tests: K10001 object-self-recursion
//! tests: K10002 object-expression-implicit-return-types-are-flagged
// An object expression's functions take part in implicit return types as
// declared functions do: a cycle among them is K10001, a `throw` body K10002,
// and a call reads the type the callee's expression body gives it.
fun cycles() {
    val selfRecursive = object {
        fun again() = again()
                 // ^^^^^^^^^ K10001 object-self-recursion
    }
    val mutual = object {
        fun ping() = pong()
                // ^^^^^^^^ K10001 object-mutual-recursion
        fun pong() = ping()
                // ^^^^^^^^ K10001 object-mutual-recursion
    }
}

fun throwing() {
    val thrower = object {
        fun fail() = throw RuntimeException()
                // ^^^^^^^^^^^^^^^^^^^^^^^^^^ K10002 object-function-throw-body
    }
}

fun reads() {
    val numbers = object {
        fun one() = 1
    }
    val text: String = numbers.one()
                    // ^^^^^^^^^^^^^ K08001 object-function-implicit-return-type
}
