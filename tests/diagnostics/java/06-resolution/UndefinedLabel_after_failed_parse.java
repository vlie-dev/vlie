//! tests: J06002 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=092cf106793a45e8 compiler.err.undef.label@7:20 compiler.err.unreachable.stmt@9:13 compiler.err.illegal.start.of.expr@9:21
// javac resolves a label while it attributes, which it never does once the
// parse failed.
class Loops {
    void m() {
        for (;;) { break nowhere; }
//~^ J06002
        int x = 1 + ;
//~^ J01008
    }
}
