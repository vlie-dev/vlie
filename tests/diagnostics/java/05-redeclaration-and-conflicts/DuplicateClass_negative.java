//! tests: J05001 two-modules
//! expect: none
//! verdict: javac 27.0.1.1 reject h=17d84c5cf514f4fa compiler.err.duplicate.class@11:8
// ===== file: dep/Widget.java =====
// MODULE: :dep
package p;
public class Widget {}
// ===== file: plugin/Widget.java =====
// MODULE: :plugin
package p;
public class Widget { int x; }
