//! release: 25
//! tests: J00032 mixed-tab-and-space-indent
//! xlint: text-blocks
//! verdict: javac 25.0.5 accept h=2b774aa85fb7b34d compiler.warn.inconsistent.white.space.indentation@7:20 compiler.warn.trailing.white.space.will.be.removed@7:20
@SuppressWarnings("text-blocks")
class Blocks {
    String mixed = """
            spaces
			tabs
            """;
    //~^^^^ J00032 mixed-tab-and-space-indent
    //~^^^^^ J00031 closing-line-deeper-than-tab-indent
}
