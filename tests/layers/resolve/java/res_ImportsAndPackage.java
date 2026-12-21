// ===== file: lib/Helper.java =====
package com.example.lib;

public class Helper {
    public static int CONST;
}

// ===== file: app/Sibling.java =====
package com.example.app;

class Sibling {
}

// ===== file: app/Main.java =====
package com.example.app;

import com.example.lib.Helper;

class Main {
    void test() {
        Helper h = null;
        Sibling s = null;
        int c = Helper.CONST;
        Object u = Unknown;
    }
}
