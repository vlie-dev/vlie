//! verdict: javac 27.0.1.1 reject h=98eb3201fdb3a718 compiler.err.package.empty.or.not.found@3:20 compiler.err.package.empty.or.not.found@5:20 compiler.err.package.clash.from.requires@7:1
// ===== file: a/module-info.java =====
module a { exports pkg; }
// ===== file: b/module-info.java =====
module b { exports pkg; }
// ===== file: m/module-info.java =====
module m { requires a; requires b; }
//~^ J25007 package-exported-by-two-required-modules
