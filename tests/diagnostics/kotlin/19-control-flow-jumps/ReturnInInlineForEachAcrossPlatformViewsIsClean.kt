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
// ===== file: jvmMain/JvmConsumer.kt =====
// MODULE: jvmMain -> refines:javaMain
package p

fun jvmFirstPrefix(value: String, prefixes: List<String>): String {
    prefixes.forEach { prefix ->
        if (value.startsWith(prefix)) return prefix
    }
    return value.firstPrefix(prefixes)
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
