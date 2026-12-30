//! release: 16
//! tests: J27003 non-sealed-modifier
//! verdict: javac 27.0.1.1 reject h=6ba55280669b53fb compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@6:1 compiler.err.non.sealed.with.no.sealed.supertype@6:12
class Shape {}

non-sealed class Circle extends Shape {}
//~^ J27003 non-sealed-modifier
//~^^ J14023
