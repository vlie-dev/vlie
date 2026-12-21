//! verdict: javac 25.0.5 reject h=5e3e0ef1e94f5460 compiler.err.var.not.initialized.in.default.constructor@2:21 compiler.err.var.not.initialized.in.default.constructor@2:44
class D { final int a; int b; final String s; }
                 // ^ J21004 blank-final-field
                                        // ^ J21004 blank-final-field
