//! release: 14
//! tests: J27001 space-escape-below-release-15
//! verdict: javac 27.0.1.1 reject h=3f2a13a185fef257 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.text.blocks,-)@5:24
class Escapes {
    String padded = "a\sb";
//                  ^^^^^^ J27001 space-escape-below-release-15
}
