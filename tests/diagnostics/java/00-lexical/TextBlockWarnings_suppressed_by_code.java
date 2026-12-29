//! tests: J00031 suppressed-by-code
//! tests: J00032 suppressed-by-code
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=031f8df0cf7db1c5 compiler.warn.inconsistent.white.space.indentation@7:24 compiler.warn.trailing.white.space.will.be.removed@7:24 compiler.warn.inconsistent.white.space.indentation@13:24 compiler.warn.trailing.white.space.will.be.removed@13:24 compiler.warn.inconsistent.white.space.indentation@19:37 compiler.warn.trailing.white.space.will.be.removed@19:37 compiler.warn.inconsistent.white.space.indentation@25:22 compiler.warn.trailing.white.space.will.be.removed@25:22
class TextBlockWarningsSuppressedByCode {
    @SuppressWarnings({"J00031", "J00032"})
    String annotated = """
        text\u0020
	second
        """;

    // noinspection J00031, J00032
    String commented = """
        text\u0020
	second
        """;

    @SuppressWarnings("J00031")
    String onlyTrailingSuppressed = """
        text\u0020
	second
        """;
    //~^^^^ J00032 suppressed-by-code

    String visible = """
        text\u0020
	second
        """;
    //~^^^^ J00031 suppressed-by-code
    //~^^^^^ J00032 suppressed-by-code
}
