//! tests: J33014 target-below-the-source-level
//! tests: J33054 target-below-the-source-level
//! source: 8
//! options: -target 7
//! compilation: J33054
//! verdict: javac 27.0.1.1 reject h=8cb5fe6588422a1a compiler.err.source.target.conflict@0:0
// A target below the source level is javac's `source.target.conflict`, which
// `Arguments.validate` reports in place of `option.removed.target`.
class TargetBelowSource {
}
