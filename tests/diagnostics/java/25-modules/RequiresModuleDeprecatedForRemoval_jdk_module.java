//! release: 25
//! tests: J25041 requires-jdk-module-deprecated-for-removal
//! verdict: javac 25.0.5 accept h=a53ca43e30067780 compiler.warn.has.been.deprecated.for.removal.module@6:17 compiler.warn.has.been.deprecated.for.removal.module@8:28
// ===== file: app/module-info.java =====
module app {
    requires jdk.jsobject;
    //~^ J25041 requires-jdk-module-deprecated-for-removal
    requires transitive jdk.jstatd;
    //~^ J25041 requires-jdk-module-deprecated-for-removal
    requires java.sql;
}
