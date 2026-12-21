// ===== file: lib/MathUtil.java =====
package com.example.lib;

public class MathUtil {
    public static int square(int x) {
        return x * x;
    }

    public static int cube(int x) {
        return x * x * x;
    }
}

// ===== file: app/Main.java =====
package com.example.app;

import static com.example.lib.MathUtil.*;

class Main {
    int x = square(4) + cube(2);
}
