//! tests: J25039 provider-return-type-and-transitive-bounds
//! verdict: javac 27.0.1.1 reject h=c0523301b951b334 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@32:10 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@34:10
// ===== file: m/p/S.java =====
package p;
public interface S {}
// ===== file: m/q/Bounded.java =====
package q;
public class Bounded {
    public static <A extends p.S, B extends A> B provider() { return null; }
}
// ===== file: m/q/Unbounded.java =====
package q;
public class Unbounded {
    public static <A extends Object, B extends A> B provider() { return null; }
}
// ===== file: m/q/NestedGood.java =====
package q;
public class NestedGood {
    static class Good implements p.S {}
    public static Good provider() { return null; }
}
// ===== file: m/q/NestedBad.java =====
package q;
public class NestedBad {
    static class Bad {}
    public static Bad provider() { return null; }
}
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.S with q.Bounded, q.NestedGood,
        q.Unbounded,
        //~^ J25039 provider-variable-not-subtype
        q.NestedBad;
        //~^ J25039 provider-nested-not-subtype
}
