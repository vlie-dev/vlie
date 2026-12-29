//! tests: J24010 visible-class-in-exported-package-without-constructor
//! xlint: missing-explicit-ctor
//! verdict: javac 27.0.1.1 accept h=3345f0dab3419a42 compiler.warn.missing-explicit-ctor@11:8 compiler.warn.missing-explicit-ctor@13:12 compiler.warn.missing-explicit-ctor@15:22 compiler.warn.missing-explicit-ctor@17:28 compiler.warn.missing-explicit-ctor@20:9
// ===== file: m/module-info.java =====
module m {
    exports q;
}
// ===== file: m/q/Out.java =====
package q;

public class Out {
    //~^ J24010 visible-class-in-exported-package-without-constructor
    public class Inner {}
    //~^ J24010 visible-class-in-exported-package-without-constructor
    protected static class Nested {}
    //~^ J24010 visible-class-in-exported-package-without-constructor
    public abstract static class Base {}
    //~^ J24010 visible-class-in-exported-package-without-constructor
    public interface Api {
        class Impl {}
        //~^ J24010 visible-class-in-exported-package-without-constructor
    }
}
