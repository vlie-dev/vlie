//! verdict: kotlinc 2.5.0 accept h=9cd237693b964464
//! language-version: 2.4
//! options: -Xcontext-sensitive-resolution
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
import java.io.File
import java.lang.reflect.InvocationTargetException

interface ReplExceptionCause { fun StringBuilder.appendCause() }
fun render(cause: Throwable?): String = buildString {
    if (cause != null) when (cause) {
        is InvocationTargetException -> {
            val target: Throwable? = cause.targetException
            appendLine(target.toString())
        }
        is ReplExceptionCause -> cause.run { appendCause() }
        else -> appendLine(cause.toString())
    }
}
fun <T> assertEquals(expected: T, actual: T, message: String?) {}
fun <T: Any> assertNotNull(value: T?, message: String?): T = TODO()
fun cacheTests(cache: Map<Int, String>, hashes: List<Int>) {
    assertEquals(cache.size, hashes.size, "Cache should contain all scripts")
    for (hashcode in hashes) assertNotNull(cache[hashcode], "Cached script should not be null")
}
enum class Mode { K1, K2 }
fun mode(mode: Mode): String = when (mode) { K1 -> "one"; K2 -> "two" }
fun renderValue(value: Any?): String = value.toString()
class Manager { fun isDescriptor(file: File): Boolean = true }
fun files(home: File, manager: Manager): Map<String,String> = home.listFiles(manager::isDescriptor).orEmpty().toList().mapNotNull { file: File ->
    val name = file.nameWithoutExtension
    runCatching { name to file.readText() }.getOrNull()
}.toMap()
