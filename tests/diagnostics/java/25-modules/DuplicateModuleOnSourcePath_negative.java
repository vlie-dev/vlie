//! tests: J25036 each-directory-declares-its-own-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d4c079c472066007
// ===== file: a/module-info.java =====
module a {}
// ===== file: b/module-info.java =====
module b { requires a; }
