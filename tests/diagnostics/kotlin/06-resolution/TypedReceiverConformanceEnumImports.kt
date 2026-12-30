//! verdict: kotlinc 2.4.21 accept h=ffc013279bdbde3a
//! language-version: 2.0
//! api-version: 2.0
//! at: K46001@16:42
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: library/Signal.kt =====
package library
enum class Level { ON, OFF }
// ===== file: Use.kt =====
package probe
import library.Level.ON
import library.Level.OFF
import java.util.logging.Level
fun library.Level.toJavaLevel(): Level = when (this) {
    ON -> Level.INFO
    OFF -> Level.OFF
}
