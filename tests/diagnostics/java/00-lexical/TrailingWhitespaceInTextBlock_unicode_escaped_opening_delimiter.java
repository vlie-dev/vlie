//! tests: J00031 unicode-escaped-opening-delimiter
//! xlint: text-blocks
//! verdict: javac 27.0.1.1 accept h=f3892e3e01fd601d compiler.warn.trailing.white.space.will.be.removed@6:16
class Checks {
    String text() {
        return \u0022""
            hello   
            """;
//~^^^ J00031 unicode-escaped-opening-delimiter
    }
}
