//! verdict: javac 27.0.1.1 reject h=b9490f22cbf2db9b compiler.err.service.implementation.no.args.constructor.not.public@15:10 compiler.err.service.implementation.doesnt.have.a.no.args.constructor@17:10
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/Constant.java =====
package q; public enum Constant implements p.S { A, B() }
// ===== file: m/q/Sized.java =====
package q; public record Sized(int size) implements p.S {}
// ===== file: m/q/Empty.java =====
package q; public record Empty() implements p.S {}
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.S with
        q.Empty,
        q.Constant,
        //~^ J25031 enum-implementation
        q.Sized;
        //~^ J25030 record-with-components
}
