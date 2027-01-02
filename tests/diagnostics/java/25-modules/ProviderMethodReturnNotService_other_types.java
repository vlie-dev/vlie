//! verdict: javac 27.0.1.1 reject h=161055e359fa7b7b compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@18:10 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@20:10 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@22:10
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/Nothing.java =====
package q; public class Nothing implements p.S { public static void provider() {} }
// ===== file: m/q/Array.java =====
package q; public class Array { public static p.S[] provider() { return null; } }
// ===== file: m/q/Variable.java =====
package q; public class Variable { public static <T> T provider() { return null; } }
// ===== file: m/q/Bounded.java =====
package q; public class Bounded {
    public static <T extends Object & p.S> T provider() { return null; }
}
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.S with
        q.Nothing,
        //~^ J25039 provider-returns-no-class
        q.Array,
        //~^ J25039 provider-returns-no-class
        q.Variable,
        //~^ J25039 provider-returns-type-variable
        q.Bounded;
}
