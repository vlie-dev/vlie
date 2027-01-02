//! tests: J04006 public-or-same-package-type-by-qualified-name
//! varies: a lexical class or type variable shadows a package of the same name
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3ae7c0eec37fb638
// ===== file: p/Hidden.java =====
package p;
class Hidden {}
// ===== file: q/Use.java =====
package q;
class Use {
    static class p { static class Hidden {} }
    p.Hidden member;
}
class Holder { static class Hidden {} }
class Generic<p extends Holder> { p.Hidden member; }
class LocalUse {
    void m() {
        class p { static class Hidden {} }
        p.Hidden local;
    }
}
