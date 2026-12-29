//! verdict: javac 27.0.1.1 reject h=4fcae21fcb9f043a compiler.err.var.not.initialized.in.default.constructor@3:15
class D {
    final int z;
//            ^ J21004 initializer-block-assigns-on-one-path
    { if (Math.random() > 0.5) z = 1; }
}
