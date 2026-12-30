//! tests: J01094 unnamed-local-release-21
//! release: 21
//! verdict: javac 27.0.1.1 reject h=6527304818e09365 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.unnamed.variables,-)@4:26
class T { void f() { int _; } } //~ J27008
