//! tests: J00031 blank-lines-within-indentation
//! expect: none
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=1d8b3db12bdaf5ef
class Blocks {
    String a = """
            first
\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020
            second
\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020\uu0020
            third
            """;
    String b = """
    first

""";
    String c = """
            test""";
    String d = """
            test\
            """;
}
