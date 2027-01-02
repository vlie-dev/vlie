//! tests: J25009 service-not-provided-yet
//! verdict: javac 27.0.1.1 reject h=55273f3f9c434ff4 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@12:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@15:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@17:15
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/q/A.java =====
package q; public class A implements p.S {}
// ===== file: m/module-info.java =====
// The first directive names no class that provides `p.S`, and `p.Gone` is no
// service.
module m {
    exports p;
    provides p.S with q.Gone;
    //~^ J06007 service-type-missing-from-existing-package
    provides p.S with q.A;
    provides p.Gone with q.A;
    //~^ J06007 service-type-missing-from-existing-package
    provides p.Gone with q.A;
    //~^ J06007 service-type-missing-from-existing-package
}
