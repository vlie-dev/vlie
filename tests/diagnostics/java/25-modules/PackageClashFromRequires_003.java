//! verdict: javac 25.0.5 reject h=3af7173c996aaec5 compiler.err.package.empty.or.not.found@3:20 compiler.err.package.empty.or.not.found@5:20 compiler.err.package.clash.from.requires@7:1
// ===== file: x/module-info.java =====
module x { exports shared; }
// ===== file: y/module-info.java =====
module y { exports shared; }
// ===== file: z/module-info.java =====
module z { requires java.base; requires x; requires y; }
//~^ J25007 package-exported-by-two-required-modules
