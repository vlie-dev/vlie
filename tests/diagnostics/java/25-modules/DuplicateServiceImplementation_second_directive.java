//! varies: the second directive repeats an implementation of the first.
//! verdict: javac 27.0.1.1 reject h=e4c7500c131a669f compiler.err.repeated.provides.for.service@14:15 compiler.err.duplicate.provides@14:29
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/A.java =====
package q; public class A implements p.S {}
// ===== file: m/q/B.java =====
package q; public class B implements p.S {}
// ===== file: m/module-info.java =====
import q.A;
module m {
    exports p;
    provides p.S with A;
    provides p.S with q.B, q.A;
    //~^ J25009 two-provides-one-service
    //~^^ J25025 implementation-in-two-directives
}
