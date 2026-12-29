//! verdict: javac 27.0.1.1 reject h=fe1b3bf5f4478f8c compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@4:19 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@6:47
// ===== file: m/module-info.java =====
module m {
    uses java.util.Nope;
//~^ J06007 service-type-missing-from-existing-package
    provides java.lang.Runnable with java.lang.Nope;
//~^ J06007 service-type-missing-from-existing-package
}
