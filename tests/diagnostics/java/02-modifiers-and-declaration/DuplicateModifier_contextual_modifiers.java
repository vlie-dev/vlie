//! verdict: javac 27.0.1.1 reject h=fcb1ff78eb61c328 compiler.err.repeated.modifier@4:8 compiler.err.repeated.modifier@6:16
// `sealed` and `non-sealed` are identifiers to the lexer and repeat like any
// modifier.
sealed sealed interface A permits B {} //~ J02008 repeated-contextual-modifier

non-sealed non-sealed interface B extends A {} //~ J02008 repeated-contextual-modifier
