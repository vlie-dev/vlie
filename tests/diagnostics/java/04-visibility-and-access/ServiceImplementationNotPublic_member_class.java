//! verdict: javac 27.0.1.1 reject h=c4ad3a1fc2308c5f compiler.err.not.def.public@21:16 compiler.err.not.def.public@23:16
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/Outer.java =====
package q; public class Outer {
    protected static class Kept implements p.S {}
    private static class Own implements p.S {}
    public static class Open implements p.S {}
}
// ===== file: m/q/Closed.java =====
package q; class Closed {
    public static class Open implements p.S {}
}
// ===== file: m/module-info.java =====
// Only the access of the class itself counts, not that of the class around it.
module m {
    exports p;
    provides p.S with
        q.Outer.Open,
        q.Closed.Open,
        q.Outer.Kept,
        //~^ J04008 member-class-implementation
        q.Outer.Own;
        //~^ J04008 member-class-implementation
}
