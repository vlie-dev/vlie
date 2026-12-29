//! release: 14
//! verdict: javac 27.0.1.1 reject h=4fcb7358908d0d5c compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.text.blocks,-)@4:16 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:13
class T {
    String s = """
        a
        """;
//~^^^ J27001 beside-later-stage-errors
    int x = "s";
//~^ J08001
}
