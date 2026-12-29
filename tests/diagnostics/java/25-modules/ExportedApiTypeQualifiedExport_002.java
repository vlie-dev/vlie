//! tests: J25022 other-module-package-exported-to-named-modules
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=a8e3a41b9db6ba48 compiler.warn.leaks.not.accessible.unexported.qualified(-,kindname.class)@23:12
// ===== file: lib/module-info.java =====
module lib {
    exports lib.q to m;
}
// ===== file: lib/lib/q/LQ.java =====
package lib.q;

public class LQ {}
// ===== file: m/module-info.java =====
module m {
    requires transitive lib;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.q.LQ;

public class Api {
    public LQ q() { return null; }
    //~^ J25022 other-module-package-exported-to-named-modules
}
