//! verdict: javac 27.0.1.1 reject h=0e9bb9b0b4688930 compiler.err.record.cannot.declare.instance.fields@3:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@5:24
record Box(int w) {
    int area;
//~^ J14006 beside-later-stage-errors
    void m() { int x = "s"; }
//~^ J08001
}
