//! tests: J25021 declaring-package-not-exported-to-all
//! expect: none
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=ac5053cd6b0bce9b
// ===== file: other/module-info.java =====
module other {
    requires m;
}
// ===== file: m/module-info.java =====
module m {
    exports m.api;
    exports m.qual to other;
}
// ===== file: m/m/api/Api.java =====
package m.api;

public class Api {}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/qual/Q.java =====
package m.qual;

import m.internal.I;

public class Q {
    public I get() { return null; }
}
