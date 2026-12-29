//! tests: J00031 form-feed-or-separator-splits-line
//! xlint: text-blocks
//! verdict: javac 25.0.5 accept h=f06f298e254675fb compiler.warn.trailing.white.space.will.be.removed@5:16 compiler.warn.trailing.white.space.will.be.removed@9:16 compiler.warn.trailing.white.space.will.be.removed@13:16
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
