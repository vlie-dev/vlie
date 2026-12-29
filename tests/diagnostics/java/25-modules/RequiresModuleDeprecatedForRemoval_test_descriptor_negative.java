//! tests: J25041 requires-module-only-a-test-descriptor-deprecates-for-removal
//! expect: none
//! test-modules: :old-test
//! verdict: javac 27.0.1.1 accept h=42ea1e28157c40eb
// ===== file: old/module-info.java =====
// MODULE: :old ->
module old {}
// ===== file: test/old/module-info.java =====
// MODULE: :old-test -> :old
@Deprecated(forRemoval = true)
module old {}
// ===== file: app/module-info.java =====
// MODULE: :app -> :old
module app {
    requires old;
}
