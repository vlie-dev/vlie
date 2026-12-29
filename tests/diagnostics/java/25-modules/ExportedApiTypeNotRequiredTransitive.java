//! tests: J25023 plain-requires
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=f1bbb79bae5914f9 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@23:12 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@25:24
// ===== file: lib/module-info.java =====
module lib {
    exports lib.pub;
}
// ===== file: lib/lib/pub/LibType.java =====
package lib.pub;

public class LibType {}
// ===== file: m/module-info.java =====
module m {
    requires lib;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.pub.LibType;

public class Api {
    public LibType get() { return null; }
    //~^ J25023 plain-requires
    protected void put(LibType value) {}
    //~^ J25023 plain-requires
}
