//! tests: J06007 declaration-names-missing-type-of-existing-package
//! verdict: javac 27.0.1.1 reject h=20ff634b6f4662df compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:31 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@10:6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:56
// ===== file: p/Present.java =====
package p;

public class Present {}
// ===== file: Holder.java =====
class Holder extends java.util.Nope {
//~^ J06007 declaration-names-missing-type-of-existing-package
    p.Absent absent;
    //~^ J06007 declaration-names-missing-type-of-existing-package

    void take(java.lang.Missing missing) throws java.io.NoSuchProblem {}
    //~^ J06007 declaration-names-missing-type-of-existing-package
    //~^^ J06007 declaration-names-missing-type-of-existing-package
}
