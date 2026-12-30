// ===== file: p/E.java =====
package p;

public enum E { X, Y, Z }
// ===== file: p/Ann.java =====
package p;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface Ann { E e(); }
// ===== file: p/D.java =====
package p;

public @interface D { E e() default E.Z; }
// ===== file: p/R.java =====
package p;

public record R(@Ann(e = E.Y) int x) {}
// ===== file: p/S.java =====
package p;

public record S(@Ann(e = E.Y) int x) {
    public S(int x) {
        this.x = x;
    }
}
// ===== file: p/C.java =====
package p;

public class C {
    void body() {
        int a = 1;
        a++;
    }

    @Ann(e = E.X) int first, second;

    @Ann(e = E.Y) void m(@Ann(e = E.Z) int q) {}
}
