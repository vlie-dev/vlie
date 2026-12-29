//! tests: J00031 closing-delimiter-at-line-start
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=d9a04a647ae03ba3 compiler.warn.trailing.white.space.will.be.removed@5:16 compiler.warn.trailing.white.space.will.be.removed@8:16
class Blocks {
    String a = """
            \u000D""";
    //~^^ J00031 closing-delimiter-at-line-start
    String b = """
    first
\uu0020
""";
    //~^^^^ J00031 closing-delimiter-at-line-start
}
