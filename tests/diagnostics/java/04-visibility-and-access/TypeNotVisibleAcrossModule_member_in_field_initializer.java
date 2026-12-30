//! tests: J04002 member-through-class-of-unexported-package-in-field-initializer
//! verdict: javac 27.0.1.1 reject h=9b421cc5e26b4e82 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported,-)@31:33 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported,-)@33:41
// ===== file: apib/module-info.java =====
module apib {
    exports api2;
}
// ===== file: apib/api2/Api.java =====
package api2;

public class Api {
    public static api2.internal.Hidden hidden() {
        return null;
    }
}
// ===== file: apib/api2/internal/Hidden.java =====
package api2.internal;

public class Hidden {
    public int size() {
        return 0;
    }
}
// ===== file: impl/module-info.java =====
module impl {
    requires apib;
}
// ===== file: impl/impl/Impl.java =====
package impl;

public class Impl {
    int size = api2.Api.hidden().size();
    //~^ J04002 member-through-class-of-unexported-package-in-field-initializer
    static int count = api2.Api.hidden().size();
    //~^ J04002 member-through-class-of-unexported-package-in-field-initializer
}
