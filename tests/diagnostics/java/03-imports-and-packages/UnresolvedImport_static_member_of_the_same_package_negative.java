//! tests: J03001 static-member-of-the-same-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=13db92dd7597d669
// ===== file: a/Owner.java =====
package a;

public class Owner {
    static int hidden;
    protected static int inherited;
}
// ===== file: a/More.java =====
package a;

public class More {
    static int starred;
}
// ===== file: a/User.java =====
package a;

import static a.More.*;
import static a.Owner.hidden;
import static a.Owner.inherited;

class User {
    int f() {
        return hidden + inherited + starred;
    }
}
