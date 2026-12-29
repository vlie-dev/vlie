//! tests: K32001 beside-suppression-annotation
//! varies: an import names the other annotation, and an alias the real one
// ===== file: my.kt =====
package my

annotation class Suppress(vararg val names: String)

// ===== file: imported.kt =====
package imported

import kotlin.Suppress as Silence
import my.Suppress

@Suppress("DIVISION_BY_ZERO") val other = 1 / 0
//                                        ^^^^^ K32001 beside-suppression-annotation
@Silence("DIVISION_BY_ZERO") val renamed = 1 / 0
