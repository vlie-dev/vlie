//! tests: J05001 two-modules
//! expect: none
//! verdict: javac 25.0.5 accept h=46417c2acdbc19cf
// ===== file: dep/Widget.java =====
// MODULE: :dep ->
package p;
public class Widget {}
// ===== file: plugin/Widget.java =====
// MODULE: :plugin ->
package p;
public class Widget { int x; }
