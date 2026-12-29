//! tests: K19009 binary-inline-lambda
//! verdict: kotlinc 2.4.20 accept h=832a609933b55832
//! expect: none
// ===== file: jvmMain/JvmConsumer.kt =====
// MODULE: jvmMain -> refines:javaMain
package p

fun jvmUse(value: String, prefixes: List<String>): String = value.firstPrefix(prefixes)
// ===== file: androidMain/AndroidConsumer.kt =====
// MODULE: androidMain -> refines:javaMain
package p

fun androidUse(value: String, prefixes: List<String>): String = value.firstPrefix(prefixes)
// ===== file: javaMain/FirstPrefix.kt =====
// MODULE: javaMain ->
package p

fun String.firstPrefix(prefixes: List<String>): String {
    prefixes.forEach { prefix ->
        if (startsWith(prefix)) return prefix
    }
    return this
}
