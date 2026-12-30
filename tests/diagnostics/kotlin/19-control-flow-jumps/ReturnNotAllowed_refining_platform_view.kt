//! verdict: kotlinc 2.4.20 reject h=cc2789f9db4bf498 RETURN_NOT_ALLOWED@18:16 RETURN_NOT_ALLOWED@20:22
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
            // ^^^^^^^^^^^^^^ K19009 refining-platform-view
    runCrossinline { return "cross" }
                  // ^^^^^^^^^^^^^^ K19009 refining-platform-view
    return "done"
}
