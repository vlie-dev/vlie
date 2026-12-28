// ===== file: javaMain/Runners.kt =====
// MODULE: javaMain ->
package p

fun runPlain(action: () -> Unit) {
    action()
}

inline fun runCrossinline(crossinline action: () -> Unit) {
    action()
}
// ===== file: jvmMain/JvmConsumer.kt =====
// MODULE: jvmMain -> refines:javaMain
package p

fun jvmInvalid(): String {
    runPlain { return "plain" }
            // ^^^^^^^^^^^^^^ K19009
    runCrossinline { return "cross" }
                  // ^^^^^^^^^^^^^^ K19009
    return "done"
}
