//! tests: J00031 blank-line-past-indentation
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=f0bd4c052ac9bb1b compiler.warn.trailing.white.space.will.be.removed@5:16 compiler.warn.trailing.white.space.will.be.removed@11:16
class Blocks {
    String a = """
            first
            \uu0020\uu0020
            second
            """;
    //~^^^^^ J00031 blank-line-past-indentation
    String b = """
            first
            \u0009
            """;
    //~^^^^ J00031 blank-line-past-indentation
}
