// ===== file: lib/Lib.kt =====
package lib

class Helper

// ===== file: app/ByDiktatRule.kt =====
@file:Suppress("UNUSED_IMPORT")
package app

import lib.Helper

fun diktatRule(x: Int): Int = x / 0 //~ K32001
