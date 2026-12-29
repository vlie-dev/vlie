//! release: 14
//! verdict: javac 27.0.1.1 reject h=2e8028fff8566dad compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.text.blocks,-)@5:16
class T {
//~v J27001 below-release-15
    String s = """
        hi
        """;
}
