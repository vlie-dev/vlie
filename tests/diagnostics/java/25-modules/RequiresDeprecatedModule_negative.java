//! tests: J25040 requires-module-not-deprecated
//! xlint: deprecation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=08e29d6b27cc420f
// ===== file: lib/module-info.java =====
@SuppressWarnings("unused")
module lib {}
// ===== file: app/module-info.java =====
module app {
    requires lib;
}
