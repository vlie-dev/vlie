//! varies: explicit build module tags
//! verdict: javac 27.0.1.1 reject h=dfd226b378ed2def compiler.err.duplicate.class@10:1
// ===== file: dep/main/Widget.java =====
// MODULE: :dep
package p;
public class Widget {}
// ===== file: dep/test/Widget.java =====
// MODULE: :dep
package p;
class Widget { int x; }
//~^ J05001 two-files-one-module
