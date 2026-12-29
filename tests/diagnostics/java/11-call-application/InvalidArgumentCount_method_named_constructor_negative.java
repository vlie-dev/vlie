//! tests: J11001 method-named-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ab21155c9f9ee63c
// ===== file: Matchers.java =====
package m;

public class Matchers {
    public Matchers(int x) {}

    public static Matchers constructor() {
        return null;
    }

    public Matchers forClass(String s) {
        return this;
    }
}
// ===== file: Use.java =====
package u;

import static m.Matchers.constructor;

class Use {
    Use(String flags) {}

    Object imported() {
        return constructor().forClass("x");
    }
}
// ===== file: Own.java =====
package u;

class Own {
    Own(int a, int b) {}

    static Own constructor() {
        return null;
    }

    Object declared() {
        return constructor();
    }
}
