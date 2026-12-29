//! tests: J01094 unnamed-local-force-preview
//! options: -XDforcePreview
//! verdict: javac 27.0.1.1 reject h=a7c8037000adcb5a compiler.err.preview.feature.disabled.plural(compiler.misc.feature.unnamed.variables,-)@4:26 compiler.err.expected@4:27
class T { void f() { int _; } } //~ J27011
//~^ J01094 unnamed-local-force-preview
