//! release: 15
//! verdict: javac 27.0.1.1 reject h=0fde18981f8fa2d9 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.records,-)@3:1
record Point(int x, int y) {}
//~^ J27002 below-release-16
