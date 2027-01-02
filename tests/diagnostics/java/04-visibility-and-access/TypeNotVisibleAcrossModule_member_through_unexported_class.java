//! tests: J04002 member-through-class-of-unexported-package
//! verdict: javac 27.0.1.1 reject h=cbf92df8142ae3c4 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported,-)@30:26 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.not.exported,-)@33:15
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
    public void run() {}
}
// ===== file: impl/module-info.java =====
module impl {
    requires apib;
}
// ===== file: impl/impl/Impl.java =====
package impl;

public class Impl {
    void use() {
        api2.Api.hidden().run();
        //~^ J04002 member-through-class-of-unexported-package
        var hidden = api2.Api.hidden();
        hidden.run();
        //~^ J04002 member-through-class-of-unexported-package
    }
}
