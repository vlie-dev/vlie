//! tests: J25023 requires-static
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=c6cd052e4487ebf0 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@23:12
// ===== file: lib/module-info.java =====
module lib {
    exports lib.pub;
}
// ===== file: lib/lib/pub/LibType.java =====
package lib.pub;

public class LibType {}
// ===== file: m/module-info.java =====
module m {
    requires static lib;
    exports m.api;
}
// ===== file: m/m/api/Api.java =====
package m.api;

import lib.pub.LibType;

public class Api {
    public LibType field;
    //~^ J25023 requires-static
}
