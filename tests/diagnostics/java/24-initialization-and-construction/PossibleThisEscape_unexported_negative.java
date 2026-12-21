//! tests: J24011 package-not-exported
//! expect: none
//! xlint: this-escape
//! verdict: javac 25.0.5 accept h=e0d5142a76b519ec
// ===== file: m/module-info.java =====
module m {
    exports p;
}
// ===== file: m/p/Api.java =====
package p;

public class Api {}
// ===== file: m/q/Impl.java =====
package q;

public class Impl {
    public Impl() {
        init();
    }

    public void init() {}
}
