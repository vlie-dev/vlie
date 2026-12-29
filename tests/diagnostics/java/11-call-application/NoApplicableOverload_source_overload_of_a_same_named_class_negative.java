//! tests: J11002 source-overload-of-a-same-named-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4f73bbb91cb0d759
// ===== file: j/Parser.java =====
package j;

public class Parser {
    public enum Feature { P }
}
// ===== file: j/Factory.java =====
package j;

public class Factory {
    public enum Feature { A }

    public final Factory configure(Feature f, boolean b) {
        return this;
    }

    public final Factory configure(Parser.Feature f, boolean b) {
        return this;
    }
}
// ===== file: k/CborParser.java =====
package k;

public class CborParser {
    public enum Feature { C }
}
// ===== file: k/CborFactory.java =====
package k;

// Condition: a source class declares `configure(CborParser.Feature,
// boolean)` beside the inherited `configure(Factory.Feature, boolean)` and
// `configure(Parser.Feature, boolean)`. The three parameter types share the
// simple name `Feature` and are three classes, so the new method hides
// neither (JLS 8.4.8), and each bare call applies to its own overload.
public class CborFactory extends j.Factory {
    public final CborFactory configure(CborParser.Feature f, boolean b) {
        return this;
    }

    void use() {
        configure(Feature.A, false);
        configure(j.Parser.Feature.P, false);
        configure(CborParser.Feature.C, false);
    }
}
