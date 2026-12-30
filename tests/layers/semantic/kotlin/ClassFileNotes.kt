// ===== file: p/E.java =====
package p;

public enum E { X, Y, Z }
// ===== file: p/Ann.java =====
package p;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface Ann { E e(); }
// ===== file: p/K.kt =====
package p

class K(@Ann(e = E.Y) val p: Int) {
    @Ann(e = E.Z) fun m(@Ann(e = E.X) q: Int) {}
}

annotation class D(val e: E = E.Z)
