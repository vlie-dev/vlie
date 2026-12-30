//! verdict: javac 27.0.1.1 reject h=7a732b7ef1604b90 compiler.err.var.might.not.have.been.initialized@6:17
class E {
    final int w;

    E() {
        int r = w;
//              ^ J21001 field-read-before-assignment
        w = 1;
    }
}
