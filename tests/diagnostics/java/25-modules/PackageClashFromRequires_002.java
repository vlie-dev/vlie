//! verdict: javac 25.0.5 reject h=def5163e5d1ecead compiler.warn.poor.choice.for.module.name@3:8 compiler.err.package.empty.or.not.found@3:26 compiler.warn.poor.choice.for.module.name@5:8 compiler.err.package.empty.or.not.found@5:26 compiler.err.package.clash.from.requires@7:1
// ===== file: lib1/module-info.java =====
module lib1 { exports com.util; }
// ===== file: lib2/module-info.java =====
module lib2 { exports com.util; }
// ===== file: app/module-info.java =====
module app { requires lib1; requires lib2; }
//~^ J25007 package-exported-by-two-required-modules
