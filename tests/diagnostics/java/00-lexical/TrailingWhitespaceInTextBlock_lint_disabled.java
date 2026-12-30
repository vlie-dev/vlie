//! tests: J00031 lint-disabled
//! tests: J00032 lint-disabled
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0db89cc3861aa426
class TextBlockWarningsLintDisabled {
    String value = """
        text\u0020
	second
        """;
}
