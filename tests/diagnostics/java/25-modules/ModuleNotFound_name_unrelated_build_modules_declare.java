//! test-modules: :test
//! module-options: :one --module-source-path lib=one/lib
//! module-options: :two --module-source-path lib=two/lib
//! tests: J25001 requires-name-unrelated-build-modules-declare
//! verdict: javac 27.0.1.1 reject h=0ea984dee770530d compiler.err.module.not.found@18:14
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
// MODULE: :test -> :main
module app {
    requires lib;
    //~^ J25001 requires-name-unrelated-build-modules-declare
}
