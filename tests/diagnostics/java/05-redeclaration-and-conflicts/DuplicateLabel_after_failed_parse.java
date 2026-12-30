//! tests: J05004 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=bb5206efe32c3277 compiler.err.label.already.in.use@7:27 compiler.err.unreachable.stmt@9:13 compiler.err.illegal.start.of.expr@9:21
// javac checks labels while it attributes, which it never does once the
// parse failed.
class Loops {
    void m() {
        outer: for (;;) { outer: for (;;) {} }
//~^ J05004
        int x = 1 + ;
//~^ J01008
    }
}
