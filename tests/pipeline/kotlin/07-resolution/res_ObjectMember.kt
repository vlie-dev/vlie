// ===== file: lib/Helper.kt =====
package com.example.lib

object Helper {
    var CONST: Int = 0
}

// ===== file: app/Main.kt =====
package com.example.app

import com.example.lib.Helper

class Main {
    fun test() {
        val h = Helper.CONST
    }
}
