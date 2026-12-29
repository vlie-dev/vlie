//! verdict: javac 27.0.1.1 reject h=e6ed056619da5b13 compiler.err.service.implementation.no.args.constructor.not.public@9:28
// ===== file: m/p/Codec.java =====
package p; public interface Codec {}
// ===== file: m/q/Hidden.java =====
package q; public class Hidden implements p.Codec { Hidden() {} }
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.Codec with q.Hidden;
    //~^ J25031 package-private-constructor
}
