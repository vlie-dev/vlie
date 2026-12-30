//! verdict: javac 27.0.1.1 reject h=07d48c01ce4a9af1 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@17:29
// ===== file: m/svc/S.java =====
package svc;

public interface S {}
// ===== file: m/impl/Impl.java =====
package impl;

public class Impl {
    public static Impl provider() {
        return null;
    }
}
// ===== file: m/module-info.java =====
module m {
    uses svc.S;
    provides svc.S with impl.Impl;
    //~^ J25039 provider-returns-unrelated-type
}
