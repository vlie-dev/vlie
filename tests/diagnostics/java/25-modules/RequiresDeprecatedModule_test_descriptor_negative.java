//! tests: J25040 requires-module-only-a-test-descriptor-deprecates
//! xlint: deprecation
//! expect: none
//! test-modules: :old-test
//! verdict: javac 27.0.1.1 accept h=5cd2c7a216a13b3d
// ===== file: old/module-info.java =====
// MODULE: :old ->
module old {}
// ===== file: test/old/module-info.java =====
// MODULE: :old-test -> :old
@Deprecated
module old {}
// ===== file: app/module-info.java =====
// MODULE: :app -> :old
module app {
    requires old;
}
