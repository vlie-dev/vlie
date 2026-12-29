//! verdict: javac 27.0.1.1 reject h=198e950d96763afc compiler.err.illegal.char.literal.multiple.surrogates@2:20
class A { char c = '😀'; }
                // ^^^ J00010 code-point-above-bmp
