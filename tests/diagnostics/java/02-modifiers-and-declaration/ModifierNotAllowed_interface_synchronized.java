//! verdict: javac 27.0.1.1 reject h=649644f21f27cac4 compiler.err.mod.not.allowed.here@2:42
interface I { abstract synchronized void g(); }
                    // ^^^^^^^^^^^^ J02010 class-only-modifier-on-interface-method
