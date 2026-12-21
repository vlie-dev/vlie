//! verdict: javac 25.0.5 reject h=bee5be5ab606f07c compiler.err.does.not.override.abstract@2:1 compiler.err.illegal.combination.of.modifiers@2:33
class Bar { abstract native int compute(); }
                  // ^^^^^^ J02012 abstract-native-method
//~^^ J13008
