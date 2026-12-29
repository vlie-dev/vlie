//! tests: J06007 inherited-member-type-by-static-import-on-demand
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b1d0b1408f196c99
// ===== file: lib/Base.java =====
package lib;

public class Base {
    public interface Listener {
        void on();
    }
}
// ===== file: lib/Sub.java =====
package lib;

public class Sub extends Base {}
// ===== file: app/Use.java =====
package app;

import static lib.Sub.*;

// A static-import-on-demand brings in the static members `Sub` inherits,
// member types among them (JLS 7.5.4), so `Listener` is `lib.Base.Listener`.
class C implements Listener {
    public void on() {}
}

class Use {
    static lib.Base.Listener up() {
        return new C();
    }
}
