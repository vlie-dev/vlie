//! release: 27
//! verdict: javac 27.0.1.1 reject h=b66be9d432f427f6 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@3:53
class T { boolean f(Object o) { return o instanceof int i; } }
//                                                  ^^^^^ J27011 primitive-pattern-preview-release-27
