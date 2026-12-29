//! varies: nested labeled blocks
//! verdict: javac 25.0.5 reject h=f37df53f5eb4dcff compiler.err.label.already.in.use@3:35
class Foo { void baz() { label: { label: { break label; } } } }
//                                ^ J05004 nested-same-label
