//! verdict: javac 25.0.5 reject h=3495f1eccf7cde7a compiler.err.var.not.initialized.in.default.constructor@2:21
class E { final int p; final int q = 1; }
                 // ^ J21004 blank-final-field
