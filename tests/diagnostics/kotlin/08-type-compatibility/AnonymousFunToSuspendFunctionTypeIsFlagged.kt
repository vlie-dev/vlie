// An anonymous function is never `suspend`, whatever its expected type.
fun f() {
    val suspended: suspend () -> Int = fun() = 1
                                    // ^^^^^^^^^^ K08001 anonymous-fun-to-suspend-function-type
}
