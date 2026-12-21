//! verdict: javac 25.0.5 reject h=a7dc029adccfe809 compiler.err.mod.not.allowed.here@2:38 compiler.warn.strictfp@2:38
interface I { abstract strictfp void g(); }
                    // ^^^^^^^^ J02014
//~^^ J02017 strictfp-on-method
