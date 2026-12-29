//! verdict: javac 27.0.1.1 reject h=b98db9a6a2c896b9 compiler.err.doesnt.exist@4:15 compiler.err.doesnt.exist@6:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:14
// ===== file: m/module-info.java =====
module m {
    uses javax.Nope;
//~^ J06001 service-qualifier-not-a-package
    uses jdk.Nope;
//~^ J06001 service-qualifier-not-a-package
    uses java.Nope;
//~^ J06007 service-type-missing-from-existing-package
}
