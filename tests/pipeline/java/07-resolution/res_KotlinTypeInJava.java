// ===== file: lib/Codec.kt =====
package com.example.lib

class Codec {
    companion object {
        @JvmField val INSTANCE = Codec()
    }
}

// ===== file: app/Main.java =====
package com.example.app;

import com.example.lib.Codec;

class Main {
    void test() {
        Codec codec = Codec.INSTANCE;
    }
}
