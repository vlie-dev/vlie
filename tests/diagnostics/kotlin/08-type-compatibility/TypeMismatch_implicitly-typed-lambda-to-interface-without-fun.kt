//! verdict: kotlinc 2.4.20 reject h=f2aa18b0310dd372 INITIALIZER_TYPE_MISMATCH@10:20 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@10:24
// A lambda whose parameter types nothing gives stays a lambda against a
// Kotlin interface declared without `fun`: the initializer mismatches, and its
// parameter has no type.
interface Measure {
    fun length(value: String): Int
}

fun f() {
    val m: Measure = { value -> 1 }
                  // ^^^^^^^^^^^^^^ K08001 implicitly-typed-lambda-to-interface-without-fun
                    // ^^^^^ K10006 implicitly-typed-lambda-to-interface-without-fun
}
