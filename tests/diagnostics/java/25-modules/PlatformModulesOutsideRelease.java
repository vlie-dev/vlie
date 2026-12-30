//! tests: J25001 requires-platform-module-outside-release
//! at: J25001@8:5 J25001@10:5
//! verdict: javac 27.0.1.1 reject h=2f7f09ab366fad6e compiler.err.module.not.found@8:29 compiler.err.module.not.found@10:24
// ===== file: m/module-info.java =====
module m {
    requires jdk.attach;
    requires jdk.management;
    requires jdk.unsupported.desktop;
    requires java.management.rmi;
    requires jdk.crypto.ec;
}
