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
