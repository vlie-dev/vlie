// ===== file: lib/Lib.kt =====
package lib

class Helper

// ===== file: app/ByDetektRuleset.kt =====
@file:Suppress("detekt:style:UnusedImport")
package app

import lib.Helper

fun detektRuleset(x: Int): Int = x / 0 //~ K32001
