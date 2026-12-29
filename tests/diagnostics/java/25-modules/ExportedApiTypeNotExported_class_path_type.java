//! tests: J25021 class-path-type
//! xlint: exports
//! options: --add-reads m=ALL-UNNAMED
//! verdict: javac 27.0.1.1 accept h=39e6d4ed82e0fe21 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@17:22 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@19:24
// ===== file: classpath/api/api/Api.java =====
package api;

public class Api {}
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/A.java =====
package m.api;

public class A {
    public static api.Api get() { return null; }
    //~^ J25021 class-path-type
    public void put(api.Api value) {}
    //~^ J25021 class-path-type
}
