// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-import-fixes.jar, compiled with
// `kotlinc Coroutines.kt Extensions.kt -module-name import-fixes -d ../kotlin-import-fixes.jar`.
package kotlinx.coroutines

fun launch(block: () -> Unit) {
    block()
}
