//! verdict: javac 27.0.1.1 reject h=1fdfd40a2be7582f compiler.err.service.implementation.must.be.subtype.of.service.interface@20:10 compiler.err.service.implementation.must.be.subtype.of.service.interface@22:10 compiler.err.service.implementation.must.be.subtype.of.service.interface@24:10
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/Instance.java =====
package q; public class Instance { public p.S provider() { return null; } }
// ===== file: m/q/Hidden.java =====
package q; public class Hidden { static p.S provider() { return null; } }
// ===== file: m/q/Args.java =====
package q; public class Args { public static p.S provider(int x) { return null; } }
// ===== file: m/q/Factory.java =====
package q; public abstract class Factory {
    private Factory() {}
    public static p.S provider() { return null; }
}
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.S with
        q.Factory,
        q.Instance,
        //~^ J25010 provider-method-not-called
        q.Hidden,
        //~^ J25010 provider-method-not-called
        q.Args;
        //~^ J25010 provider-method-not-called
}
