//! tests: J25041 requires-jdk-module-deprecated-for-removal
//! expect: none
//! verdict: javac 25.0.5 accept h=a40459911a68c77b
// ===== file: app/module-info.java =====
@SuppressWarnings("removal")
module app {
    requires jdk.jsobject;
}
