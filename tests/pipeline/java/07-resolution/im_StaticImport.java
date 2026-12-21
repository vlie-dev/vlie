// ===== file: lib/MathUtil.java =====
package com.example.lib;

public class MathUtil {
    public static final double PI_APPROX = 3.14;

    public static int square(int x) {
        return x * x;
    }
}

// ===== file: app/Main.java =====
package com.example.app;

import static com.example.lib.MathUtil.square;

class Main {
    int x = square(4);
}
