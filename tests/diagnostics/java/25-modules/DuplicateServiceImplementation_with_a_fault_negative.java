//! tests: J25025 implementation-with-a-fault-twice
//! varies: one directive names the implementation twice.
//! verdict: javac 27.0.1.1 reject h=03cf4758e7a1e45a compiler.err.service.implementation.doesnt.have.a.no.args.constructor@19:10 compiler.err.service.implementation.doesnt.have.a.no.args.constructor@21:10
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/p/T.java =====
package p; public interface T {}
// ===== file: m/q/Args.java =====
package q; public class Args implements p.S { public Args(int x) {} }
// ===== file: m/q/Both.java =====
package q; public class Both implements p.S, p.T {}
// ===== file: m/module-info.java =====
// The fault is the one error at each name. `q.Both` stands once for each of
// two services.
module m {
    exports p;
    provides p.S with
        q.Both,
        q.Args,
        //~^ J25030 constructors-all-take-parameters
        q.Args;
        //~^ J25030 constructors-all-take-parameters
    provides p.T with q.Both;
}
