//! release: 25
//! tests: J00031 vertical-tab-or-form-feed-ends-line
//! expect: none
//! xlint: text-blocks
//! verdict: javac 25.0.5 accept h=535267327c7a46a6
class Blocks {
    String a = """
            \uu000B
            """;
    String b = """
            x\uu000B
            """;
    String c = """
            \uu000C
            """;
    String d = """
            \uu00A0
            """;
}
