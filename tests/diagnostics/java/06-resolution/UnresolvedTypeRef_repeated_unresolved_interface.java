//! tests: J06007 repeated-unresolved-interface
//! verdict: javac 27.0.1.1 reject h=29d05d6fb3a1cb9f compiler.err.cant.resolve(-,kindname.class)@3:24 compiler.err.cant.resolve(-,kindname.class)@3:33
class Twice implements Missing, Missing {}
//                     ^^^^^^^ J06007 repeated-unresolved-interface
//~^^ J06007 repeated-unresolved-interface
