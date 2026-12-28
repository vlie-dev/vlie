// ===== file: lib/Lib.kt =====
package lib

class Helper

// ===== file: app/ByDiktat.kt =====
@file:Suppress("diktat")
package app

import lib.Helper

fun diktatAll(x: Int): Int = x / 0 //~ K32001
