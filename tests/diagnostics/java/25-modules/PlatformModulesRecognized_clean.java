//! tests: J25001 requires-platform-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=38c67446ce26d66a
// ===== file: m/module-info.java =====
module m {
    requires jdk.attach;
    requires jdk.management;
    requires java.management.rmi;
}
