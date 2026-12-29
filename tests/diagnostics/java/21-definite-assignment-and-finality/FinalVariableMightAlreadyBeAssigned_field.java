//! verdict: javac 27.0.1.1 reject h=e5173ee3139a8d56 compiler.err.var.might.already.be.assigned@7:9 compiler.err.var.might.already.be.assigned@13:13
class G {
    final int q;

    G() {
        this(1);
        q = 3;
//      ^^^^^ J21002 field-assigned-after-this-call
    }

    G(int a) {
        q = a;
        this.q = 2;
//      ^^^^^^^^^^ J21002 field-assigned-twice
    }
}
