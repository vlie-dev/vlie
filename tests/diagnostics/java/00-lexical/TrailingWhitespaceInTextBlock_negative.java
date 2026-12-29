//! tests: J00031 stripped-cleanly
//! expect: none
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=90b3089368715f12
class Blocks {
    String a = """
            line
              more
            """;
    String b = """
            line
        """;
    String c = """
            line\s
            """;
}
