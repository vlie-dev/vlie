//! verdict: javac 27.0.1.1 reject h=f17ba9bcdec7b5f3 compiler.err.mod.not.allowed.here@2:36
interface I { abstract native void g(); }
                    // ^^^^^^ J02010 class-only-modifier-on-interface-method
