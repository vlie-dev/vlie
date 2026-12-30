// ===== file: lib/Outer.kt =====
package com.example.lib

class Target

class Outer {
    class Nested {
        companion object {
            val v = 1
        }
    }

    private typealias Secret = Target
    typealias PublicAlias = Target
}

// ===== file: other/Target.kt =====
package com.example.other

class Target

// ===== file: app/Main.kt =====
package com.example.app

import com.example.lib.Outer.*
import com.example.other.Target

class Main {
    class Target

    fun test() {
        val a = Nested
        val b = PublicAlias
        val c = Secret
        val d = Target
        val e = com.example.lib.Outer.Nested
    }
}
