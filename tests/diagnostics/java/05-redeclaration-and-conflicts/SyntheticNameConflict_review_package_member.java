//! tests: J05016 package-member-capture
//! verdict: javac 27.0.1.1 reject h=a29020a3567f1d06 compiler.err.cannot.generate.class(compiler.misc.synthetic.name.conflict,-)@11:5
// ===== file: q/B.java =====
package q;
public class B extends p.Outer {}
// ===== file: p/Outer.java =====
package p;
public class Outer {
    int field;
    public Outer this$0;
    class Inner extends q.B {
//  ^^^^^ J05016 package-member-capture
        class Deep { int c = field; }
    }
    static class Same extends Outer {}
    class Quiet extends Same { class Deep { int c = field; } }
}
