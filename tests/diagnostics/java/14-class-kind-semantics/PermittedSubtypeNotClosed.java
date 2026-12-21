//! verdict: javac 25.0.5 reject h=525b9e77f5bb289b compiler.err.non.sealed.sealed.or.final.expected@3:1
sealed interface I permits A {}
class A implements I {}
//~^ J14018 permitted-class-not-closed
