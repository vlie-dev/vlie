//! verdict: javac 27.0.1.1 reject h=f2b5251a01e7b5a8 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@2:53
class T { boolean f(Object o) { return o instanceof int i; } }
//                                                  ^^^^^ J27011 primitive-pattern-preview-at-latest-release
