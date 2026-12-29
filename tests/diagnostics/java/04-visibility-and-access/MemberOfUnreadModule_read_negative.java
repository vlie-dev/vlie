//! tests: J04011 member-through-class-of-read-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6bf5f26df83ebf75
// ===== file: apia/module-info.java =====
module apia {
    exports api1;
}
// ===== file: apia/api1/Api.java =====
package api1;

public class Api {
    public static void test() {}
}
// ===== file: apib/module-info.java =====
module apib {
    requires transitive apia;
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
    void use() {
        api2.Api.get().test();
        String s = api2.Api.get().toString();
    }
}
