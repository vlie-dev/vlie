//! tests: J00018 content-then-eof
//! at: J00018@5:16 J01001@7:13 J01001@9:15 J01053@9:25
//! verdict: javac 25.0.5 reject h=6afc7efbfc1e6b38 compiler.err.unclosed.text.block@5:16 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@7:5 compiler.err.expected@7:13 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:5 compiler.err.expected@9:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:16 compiler.err.premature.eof@9:25
class A {
    String s = """
    line one
    line two
//~^ J06007
    no closing delimiter
//~^ J06007
//~^^ J06007
