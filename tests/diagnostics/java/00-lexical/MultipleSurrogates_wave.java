//! verdict: javac 25.0.5 reject h=e3121157020517a0 compiler.err.illegal.char.literal.multiple.surrogates@2:20
class A { char c = '👋'; }
                // ^^^ J00010 code-point-above-bmp
