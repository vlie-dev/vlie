//! tests: J25036 each-directory-declares-its-own-module
//! expect: none
//! verdict: javac 25.0.5 accept h=d4c079c472066007
// ===== file: a/module-info.java =====
module a {}
// ===== file: b/module-info.java =====
module b { requires a; }
