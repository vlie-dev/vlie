//! tests: J25002 shared-dependency-without-cycle
//! expect: none
//! verdict: javac 25.0.5 accept h=7078272c35a41634
// ===== file: a/module-info.java =====
module a { requires b; requires c; }
// ===== file: b/module-info.java =====
module b { requires c; }
// ===== file: c/module-info.java =====
module c { }
