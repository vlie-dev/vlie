//! tests: J00031 whitespace-before-closing-delimiter
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=9b3aa5ddc0043f91 compiler.warn.trailing.white.space.will.be.removed@5:16
class Blocks {
    String a = """
            test    """;
    //~^^ J00031 whitespace-before-closing-delimiter
}
