// ===== file: lib/Lib.kt =====
package lib

class Helper

// ===== file: app/ByKtlint.kt =====
@file:Suppress("ktlint:standard:no-unused-imports")
package app

import lib.Helper

fun ktlint(x: Int): Int = x / 0 //~ K32001
