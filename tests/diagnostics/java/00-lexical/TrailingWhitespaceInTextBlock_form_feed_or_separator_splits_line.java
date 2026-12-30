//! release: 25
//! tests: J00031 form-feed-or-separator-splits-line
//! xlint: text-blocks
//! verdict: javac 25.0.5 accept h=3b89870d72c5252b compiler.warn.trailing.white.space.will.be.removed@6:16 compiler.warn.trailing.white.space.will.be.removed@10:16 compiler.warn.trailing.white.space.will.be.removed@14:16
class Blocks {
    String a = """
            \uu000Csss
            """;
    //~^^^ J00031 form-feed-or-separator-splits-line
    String b = """
            \uu001C
            """;
    //~^^^ J00031 form-feed-or-separator-splits-line
    String c = """
            \uu2000
            """;
    //~^^^ J00031 form-feed-or-separator-splits-line
}
