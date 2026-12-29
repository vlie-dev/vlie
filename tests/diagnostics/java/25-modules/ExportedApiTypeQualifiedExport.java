//! tests: J25022 own-package-exported-to-named-modules
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=4447eaba40a10194 compiler.warn.leaks.not.accessible.unexported.qualified(-,kindname.class)@23:12
// ===== file: other/module-info.java =====
module other {
    requires m;
}
// ===== file: m/module-info.java =====
module m {
    exports m.api;
    exports m.qual to other;
}
// ===== file: m/m/qual/Q.java =====
package m.qual;

public class Q {}
// ===== file: m/m/api/Api.java =====
package m.api;

import m.qual.Q;

public class Api {
    public Q q() { return null; }
    //~^ J25022 own-package-exported-to-named-modules
}
