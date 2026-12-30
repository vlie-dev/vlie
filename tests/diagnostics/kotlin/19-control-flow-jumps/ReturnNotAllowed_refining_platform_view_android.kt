//! verdict: kotlinc 2.4.20 reject h=e512a5ea37b03171 RETURN_NOT_ALLOWED@18:16 RETURN_NOT_ALLOWED@20:22
// ===== file: javaMain/Runners.kt =====
// MODULE: javaMain ->
package p

fun runPlain(action: () -> Unit) {
    action()
}

inline fun runCrossinline(crossinline action: () -> Unit) {
    action()
}
// ===== file: androidMain/AndroidConsumer.kt =====
// MODULE: androidMain -> refines:javaMain
package p

fun androidInvalid(): String {
    runPlain { return "plain" }
            // ^^^^^^^^^^^^^^ K19009 refining-platform-view
    runCrossinline { return "cross" }
                  // ^^^^^^^^^^^^^^ K19009 refining-platform-view
    return "done"
}
