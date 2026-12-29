//! tests: J25039 provider-returns-a-subtype
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8d1cd6f3281f7cd8
// ===== file: m/svc/S.java =====
package svc;

public interface S {}
// ===== file: m/impl/Impl.java =====
package impl;

public class Impl implements svc.S {
    public static Impl provider() {
        return new Impl();
    }
}
// ===== file: m/module-info.java =====
module m {
    uses svc.S;
    provides svc.S with impl.Impl;
}
