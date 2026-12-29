//! tests: J25001 requires-platform-module
//! source: 25
//! verdict: javac 25.0.5 accept h=300c3e7ea710651c compiler.warn.has.been.deprecated.for.removal.module@10:24
// ===== file: m/module-info.java =====
module m {
    requires jdk.attach;
    requires jdk.management;
    requires jdk.unsupported.desktop;
    requires java.management.rmi;
    requires jdk.crypto.ec; //~ J25041
}
