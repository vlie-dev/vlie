//! tests: K19009 binary-inline-lambda
//! verdict: kotlinc 2.4.20 accept h=51544d9d1c905c7a
//! expect: none
// ===== file: javaMain/FirstPrefix.kt =====
// MODULE: javaMain ->
package p

fun String.firstPrefix(prefixes: List<String>): String {
    prefixes.forEach { prefix ->
        if (startsWith(prefix)) return prefix
    }
    return this
}
// ===== file: androidMain/AndroidConsumer.kt =====
// MODULE: androidMain -> refines:javaMain
package p

fun androidFirstPrefix(value: String, prefixes: List<String>): String {
    prefixes.forEach { prefix ->
        if (value.startsWith(prefix)) return prefix
    }
    return value.firstPrefix(prefixes)
}
