//! test-modules: :test
//! module-options: :one --module-source-path lib=one/lib
//! module-options: :two --module-source-path lib=two/lib
//! tests: J25001 requires-name-two-build-modules-declare
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f4c2595bfd65a29e
// ===== file: one/lib/module-info.java =====
// MODULE: :one ->
module lib {}
// ===== file: two/lib/module-info.java =====
// MODULE: :two ->
module lib {}
// ===== file: app/module-info.java =====
// MODULE: :main ->
module app {}
// ===== file: test/app/module-info.java =====
// MODULE: :test -> :main, :two
module app {
    requires lib;
}
