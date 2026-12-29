//! release: 21
//! verdict: javac 27.0.1.1 reject h=d2791a51da363495 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.unnamed.variables,-)@3:26
class T { void f() { int _ = 1; } }
//                       ^ J27008 unnamed-variable-below-release-22
