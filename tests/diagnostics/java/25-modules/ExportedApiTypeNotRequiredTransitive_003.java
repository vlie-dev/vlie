//! tests: J25023 non-transitive-chain
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=08b6753656712454 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@33:12 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@35:12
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
    requires libb;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.a.LA;
import libb.b.LB;

public class Api {
    public LA a() { return null; }
    //~^ J25023 non-transitive-chain
    public LB b() { return null; }
    //~^ J25023 non-transitive-chain
}
