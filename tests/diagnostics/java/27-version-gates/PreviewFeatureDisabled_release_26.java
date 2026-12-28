//! release: 26
//! verdict: javac 26.0.2.1 reject h=faeb767fd3898a05 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@3:53
class T { boolean f(Object o) { return o instanceof int i; } }
//                                                  ^^^^^ J27011 primitive-pattern-preview-release-26
