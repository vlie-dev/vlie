//! tests: J04011 member-through-class-of-unread-jdk-module
//! verdict: javac 27.0.1.1 reject h=101ea05d118c5fa0 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.does.not.read,-)@25:30
// ===== file: apib/module-info.java =====
module apib {
    requires java.sql;
    exports api2;
}
// ===== file: apib/api2/Api.java =====
package api2;

public class Api {
    public static java.sql.Connection connection() {
        return null;
    }
}
// ===== file: impl/module-info.java =====
module impl {
    requires apib;
}
// ===== file: impl/impl/Impl.java =====
package impl;

public class Impl {
    void use() throws Exception {
        api2.Api.connection().close();
        //~^ J04011 member-through-class-of-unread-jdk-module
    }
}
