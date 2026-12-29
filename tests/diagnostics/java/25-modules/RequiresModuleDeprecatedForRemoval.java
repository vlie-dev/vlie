//! verdict: javac 27.0.1.1 accept h=f459383ba751c20f compiler.warn.has.been.deprecated.for.removal.module@7:25
// ===== file: old/module-info.java =====
@Deprecated(forRemoval = true)
module old {}
// ===== file: app/module-info.java =====
module app {
    requires transitive old;
    //~^ J25041 requires-module-deprecated-for-removal
}
