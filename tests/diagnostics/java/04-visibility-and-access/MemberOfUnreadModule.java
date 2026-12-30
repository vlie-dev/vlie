//! tests: J04011 member-through-class-of-unread-module
//! verdict: javac 27.0.1.1 reject h=46de84aed0ed1048 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.does.not.read,-)@37:23 compiler.err.not.def.access.class.intf.cant.access.reason(compiler.misc.not.def.access.does.not.read,-)@39:30
// ===== file: apia/module-info.java =====
module apia {
    exports api1;
}
// ===== file: apia/api1/Api.java =====
package api1;

public class Api {
    public static void test() {}

    public int size;
}
// ===== file: apib/module-info.java =====
module apib {
    requires apia;
    exports api2;
}
// ===== file: apib/api2/Api.java =====
package api2;

public class Api {
    public static api1.Api get() {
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
    int use() {
        api2.Api.get().test();
        //~^ J04011 member-through-class-of-unread-module
        return api2.Api.get().size;
        //~^ J04011 member-through-class-of-unread-module
    }
}
