//! tests: J00031 escaped-trailing-space
//! tests: J00032 escaped-tab-indent
//! xlint: text-blocks
//! at: J00031@9:16
//! at: J00032@9:16
//! verdict: javac 27.0.1.1 accept h=132d846e9b2bca27 compiler.warn.inconsistent.white.space.indentation@9:16 compiler.warn.trailing.white.space.will.be.removed@9:16
class Checks {
    String text() {
        return """
\u0009\u0009\u0009\u0009tab indentation
    space indentation and a trailing tab\u0009
    """;
    }
}
