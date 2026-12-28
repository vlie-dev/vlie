// ===== file: lib/Lib.kt =====
package lib

class Helper

// ===== file: app/ByDetekt1x.kt =====
@file:Suppress("UnusedImports")
package app

import lib.Helper

fun detekt1x(x: Int): Int = x / 0 //~ K32001
