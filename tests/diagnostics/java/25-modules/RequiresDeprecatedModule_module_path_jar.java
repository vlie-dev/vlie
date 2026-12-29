//! xlint: deprecation
//! tests: J25040 requires-deprecated-module-path-module
//! tests: J25041 requires-module-path-module-deprecated-for-removal
//! verdict: javac 27.0.1.1 accept h=359fb2140295b0da compiler.warn.has.been.deprecated.module@15:14 compiler.warn.has.been.deprecated.for.removal.module@17:14
// ===== file: modulepath/old/module-info.java =====
@Deprecated
module old {}
// ===== file: modulepath/gone/module-info.java =====
@Deprecated(forRemoval = true)
module gone {}
// ===== file: modulepath/kept/module-info.java =====
module kept {}
// ===== file: app/module-info.java =====
module app {
    requires old;
    //~^ J25040 requires-deprecated-module-path-module
    requires gone;
    //~^ J25041 requires-module-path-module-deprecated-for-removal
    requires kept;
}
