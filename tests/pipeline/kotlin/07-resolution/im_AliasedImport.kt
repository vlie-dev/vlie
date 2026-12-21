// ===== file: lib/Helper.kt =====
package com.example.lib

class Helper

// ===== file: app/Main.kt =====
package com.example.app

import com.example.lib.Helper as LibHelper

class Main {
    val h: LibHelper = LibHelper()
}
