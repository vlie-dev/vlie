// ===== file: lib/Lib.kt =====
package lib

class Helper

// ===== file: app/BySonar.kt =====
@file:Suppress("kotlin:S1128")
package app

import lib.Helper

fun sonar(x: Int): Int = x / 0 //~ K32001
