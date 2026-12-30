//! verdict: javac 27.0.1.1 reject h=ceb3fa1a96ca96e0 compiler.err.record.cant.declare.field.modifiers@3:14 compiler.err.mod.not.allowed.here@3:35
// `non-sealed` is one modifier of three tokens, and the components are kept.
record Point(non-sealed final int x, int y) { //~ J14020 non-sealed-component
    int sum() {
        return x + y;
    }
}
