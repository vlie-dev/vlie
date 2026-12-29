//! tests: J25022 package-exported-to-all-modules
//! expect: none
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=209dc36a554a0e83
// ===== file: other/module-info.java =====
module other {
    requires m;
}
// ===== file: m/module-info.java =====
module m {
    exports m.api;
    exports m.shared;
}
// ===== file: m/m/shared/S.java =====
package m.shared;

public class S {}
// ===== file: m/m/api/Api.java =====
package m.api;

import m.shared.S;

public class Api {
    public S s() { return null; }
}
