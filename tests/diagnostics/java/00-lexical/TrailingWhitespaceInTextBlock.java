//! tests: J00031 trailing-whitespace-or-deeper-closing-line
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=3a8f93009b42a6eb compiler.warn.trailing.white.space.will.be.removed@5:22 compiler.warn.trailing.white.space.will.be.removed@9:22
class Blocks {
    String content = """
            line   
            """;
    //~^^^ J00031 trailing-whitespace-or-deeper-closing-line
    String closing = """
            line
                """;
    //~^^^ J00031 trailing-whitespace-or-deeper-closing-line
}
