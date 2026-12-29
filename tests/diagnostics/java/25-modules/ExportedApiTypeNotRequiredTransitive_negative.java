//! tests: J25023 read-through-requires-transitive
//! expect: none
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=57b235e14cb276c2
// ===== file: lib/module-info.java =====
module lib {
    exports lib.a;
}
// ===== file: lib/lib/a/LA.java =====
package lib.a;

public class LA {}
// ===== file: libb/module-info.java =====
module libb {
    requires transitive lib;
    exports libb.b;
}
// ===== file: libb/libb/b/LB.java =====
package libb.b;

public class LB {}
// ===== file: m/module-info.java =====
module m {
    requires transitive libb;
    requires transitive java.se;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.a.LA;
import libb.b.LB;

public class Api {
    public LA a() { return null; }
    public LB b() { return null; }
    public java.sql.Connection connection() { return null; }
    public javax.sql.DataSource source() { return null; }
    public String name() { return null; }
    public <T> T any() { return null; }
}
