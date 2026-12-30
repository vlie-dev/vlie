//! verdict: javac 27.0.1.1 reject h=cba19795c622f811 compiler.err.service.implementation.is.inner@9:34
// ===== file: m/p/Codec.java =====
package p; public interface Codec {}
// ===== file: m/q/Outer.java =====
package q; public class Outer { public class Inner implements p.Codec {} }
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.Codec with q.Outer.Inner;
    //~^ J25032 inner-class
}
