//! verdict: kotlinc 2.4.20 reject h=5aed39698699cdb8 INITIALIZER_TYPE_MISMATCH@4:38
// An anonymous function is never `suspend`, whatever its expected type.
fun f() {
    val suspended: suspend () -> Int = fun() = 1
                                    // ^^^^^^^^^^ K08001 anonymous-fun-to-suspend-function-type
}
