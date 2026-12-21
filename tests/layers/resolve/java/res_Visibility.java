// ===== file: a/Owner.java =====
package com.a;

public class Owner {
    static int hidden;
    public static int shown;
}

// ===== file: b/User.java =====
package com.b;

import com.a.Owner;

class User {
    void test() {
        int v = Owner.shown;
        int h = Owner.hidden;
    }
}
