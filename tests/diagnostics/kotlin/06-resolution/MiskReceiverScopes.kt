//! verdict: kotlinc 2.5.0 reject h=7c0824ea016e042f SMARTCAST_IMPOSSIBLE@36:12 TOO_MANY_ARGUMENTS@41:80 UNRESOLVED_REFERENCE@55:32
//! tests: K17007 asserted-cross-module-property-use
//! tests: K11002 captured-list-function-invoke-arity
//! tests: K06004 recursive-path-extension-after-partition
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.nio.file.Files
import java.nio.file.Path
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract
import kotlin.reflect.KClass
import kotlin.streams.asSequence

@OptIn(ExperimentalContracts::class)
fun <T: Any> assertNotNull(value: T?): T {
    contract { returns() implies (value != null) }
    return value ?: error("missing")
}
fun <T> assertEquals(expected: T, actual: T) {}
fun <E: Throwable> failsWith(message: String, block: () -> Unit) {}
fun <T:Any> format(kclass: KClass<T>): String = when(kclass.qualifiedName) {
    null -> kclass.toString().split("class ").last()
    else -> kclass.qualifiedName.toString()
}
fun structured(pair: Pair<String, String?>): Int {
    assertNotNull(pair.second)
    return assertNotNull(pair.second).length
}
fun exception(exception: IllegalStateException) {
    assertNotNull(exception.message)
    assertEquals("message", exception.message)
}
fun invalid(pair: Pair<String, String?>): String {
    assertNotNull(pair.second)
    return pair.second //~ K17007
}
fun callbacks() {
    listOf({ 1 }, { 2 }, { 3 }).forEach {
        failsWith<IllegalArgumentException>(message="error", block={ it.invoke() })
        failsWith<IllegalArgumentException>(message="error", block={ it.invoke(1) }) //~ K11002
    }
}
fun Path.listRecursively(includeDirs: Boolean = false): List<Path> {
    val results = mutableListOf<Path>()
    listRecursively(includeDirs, results)
    return results.toList()
}
private fun Path.listRecursively(includeDirs: Boolean, results: MutableList<Path>) {
    val (dirs, files) = Files.list(this).asSequence().partition { Files.isDirectory(it) } //~ K46001
    results.addAll(files)
    if (includeDirs) results.addAll(dirs)
    dirs.forEach { it.listRecursively(includeDirs, results) } //~ K46001
}
fun badPath(path: Path) { path.missingRecursively() } //~ K06004
