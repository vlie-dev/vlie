//! tests: J25008 name-of-no-service-twice
//! verdict: javac 27.0.1.1 reject h=5c74978a94a693aa compiler.err.service.definition.is.enum@8:11 compiler.err.service.definition.is.enum@10:11 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@12:11 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@14:11
// ===== file: m/p/E.java =====
package p; public enum E { A }
// ===== file: m/module-info.java =====
module m {
    exports p;
    uses p.E;
    //~^ J25028 enum-service
    uses p.E;
    //~^ J25028 enum-service
    uses p.Gone;
    //~^ J06007 service-type-missing-from-existing-package
    uses p.Gone;
    //~^ J06007 service-type-missing-from-existing-package
}
