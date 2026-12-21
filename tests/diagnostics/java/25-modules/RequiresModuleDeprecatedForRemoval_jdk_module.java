//! tests: J25041 requires-jdk-module-deprecated-for-removal
//! verdict: javac 25.0.5 accept h=eb6da6be14f316c0 compiler.warn.has.been.deprecated.for.removal.module@5:17 compiler.warn.has.been.deprecated.for.removal.module@7:28
// ===== file: app/module-info.java =====
module app {
    requires jdk.jsobject;
    //~^ J25041 requires-jdk-module-deprecated-for-removal
    requires transitive jdk.jstatd;
    //~^ J25041 requires-jdk-module-deprecated-for-removal
    requires java.sql;
}
