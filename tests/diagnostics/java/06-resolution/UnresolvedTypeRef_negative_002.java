//! tests: J06007 type-in-dependency-module
//! tests: J06007 member-type-shadows-unrelated-module
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9b737afe22d75988
// ===== file: a/X.java =====
// MODULE: :a ->
public class X {}
// ===== file: b/Use.java =====
// MODULE: :b -> :a
class Use { Object f() { return new X(); } }
// ===== file: c/Shadow.java =====
// MODULE: :c ->
class Shadow {
    class X<T> {}
    X<String> f;
    Object g() { return new X<String>(); }
}
