//! verdict: kotlinc 2.4.20 reject h=7899fe5964c2cb31 INVISIBLE_REFERENCE@16:36
// ===== file: lib/Sheet.kt =====
// MODULE: lib ->
package lib

class Sheet

internal fun Sheet.hidden(): Int = 1
// ===== file: app/Use.kt =====
// MODULE: app -> lib
// An extension internal to a module this one is no friend of is the call's
// declaration, which the call can't access.
package app

import lib.*

fun use(sheet: Sheet): Int = sheet.hidden() //~ K04002 internal-extension-of-another-module
