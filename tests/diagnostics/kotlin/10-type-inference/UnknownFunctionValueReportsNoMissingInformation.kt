//! verdict: kotlinc 2.4.20 reject h=f0cbcd66005aff50 UNRESOLVED_REFERENCE@9:20 CANNOT_INFER_PARAMETER_TYPE@11:5 UNRESOLVED_REFERENCE@14:32 CANNOT_INFER_PARAMETER_TYPE@16:5 UNRESOLVED_REFERENCE@19:28 CANNOT_INFER_PARAMETER_TYPE@21:12 CANNOT_INFER_PARAMETER_TYPE@25:5 CANNOT_INFER_PARAMETER_TYPE@27:5
//! tests: K10003 unknown-function-value-argument
// A value whose function type names an unresolved class is an argument of
// unknown type. A function literal that only waits for its inputs isn't.
fun <T> take(action: (String) -> Unit) {}

fun <T> (() -> String).run() {}

fun value(action: (Missing) -> Unit) {
 //                ^^^^^^^ K06001
    take(action)
}

fun result(action: (String) -> Missing) {
 //                            ^^^^^^^ K06001
    take(action)
}

fun receiver(action: () -> Missing) {
 //                        ^^^^^^^ K06001
    action.run()
}

fun known(action: (String) -> Unit) {
    take(action)
 // ^^^^^^^^^^^^ K10003 unknown-function-value-argument
    take { println(it.length) }
 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^ K10003 unknown-function-value-argument
    println()
}
