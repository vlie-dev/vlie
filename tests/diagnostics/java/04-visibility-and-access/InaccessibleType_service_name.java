//! verdict: javac 27.0.1.1 reject h=ea42bd4998c4b7ce compiler.err.not.def.public.cant.access@17:11 compiler.err.not.def.public.cant.access@19:11 compiler.err.not.def.access.class.intf.cant.access@21:18 compiler.err.report.access@23:17 compiler.err.report.access@25:21
// ===== file: m/p/Hidden.java =====
package p; interface Hidden { interface Member {} }
// ===== file: m/p/Outer.java =====
package p; public class Outer {
    public interface Open {}
    protected interface Kept {}
    private interface Own {}
}
// ===== file: m/q/Impl.java =====
package q; public class Impl {}
// ===== file: m/module-info.java =====
// A module declaration is in no package, so not in `p` either.
module m {
    exports p;
    uses p.Outer.Open;
    uses p.Hidden;
    //~^ J04006 service-out-of-reach
    uses p.Hidden;
    //~^ J04006 service-out-of-reach
    uses p.Hidden.Member;
    //~^ J04006 service-out-of-reach
    uses p.Outer.Kept;
    //~^ J04006 service-out-of-reach
    provides p.Outer.Own with q.Impl;
    //~^ J04006 service-out-of-reach
}
