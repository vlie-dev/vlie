//! varies: minimal two-module default-package layout
//! verdict: javac 27.0.1.1 reject h=a574d343e0f5253d compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:37
// ===== file: a/X.java =====
// MODULE: :a ->
public class X {}
// ===== file: b/Use.java =====
// MODULE: :b ->
class Use { Object f() { return new X(); } }
//                                  ^ J06007 type-in-unrelated-module
