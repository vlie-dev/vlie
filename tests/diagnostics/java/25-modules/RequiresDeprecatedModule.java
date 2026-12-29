//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=d0b9b18725d1d2f0 compiler.warn.has.been.deprecated.module@8:14
// ===== file: old/module-info.java =====
@Deprecated
module old {}
// ===== file: app/module-info.java =====
module app {
    requires old;
    //~^ J25040 requires-deprecated-module
}
