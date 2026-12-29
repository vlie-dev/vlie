//! tests: J11002 inherited-overload-of-a-same-named-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e37123872821a30c
// ===== file: classpath/lib/j/Parser.java =====
package j;

public class Parser {
    public enum Feature { P }
}
// ===== file: classpath/lib/j/Generator.java =====
package j;

public class Generator {
    public enum Feature { G }
}
// ===== file: classpath/lib/j/Factory.java =====
package j;

public class Factory {
    public enum Feature { A }

    public final Factory configure(Feature f, boolean b) {
        return this;
    }

    public final Factory configure(Parser.Feature f, boolean b) {
        return this;
    }

    public final Factory configure(Generator.Feature f, boolean b) {
        return this;
    }
}
// ===== file: classpath/lib/k/CborParser.java =====
package k;

public class CborParser {
    public enum Feature { C }
}
// ===== file: classpath/lib/k/CborFactory.java =====
package k;

public class CborFactory extends j.Factory {
    public final CborFactory configure(CborParser.Feature f, boolean b) {
        return this;
    }
}
// ===== file: u/Use.java =====
package u;

import j.Generator;
import j.Parser;
import k.CborFactory;
import k.CborParser;

// Condition: the class-file `CborFactory` declares `configure(CborParser.Feature,
// boolean)` beside the three `configure` overloads it inherits from
// `Factory`, whose parameters are other classes named `Feature`. An
// overload of another signature hides nothing (JLS 8.4.8), so each call
// applies to the overload taking its own `Feature`, as jackson's
// `CBORFactory.configure(JsonParser.Feature, boolean)` does in
// elasticsearch.
class Use {
    static final CborFactory factory = new CborFactory();

    static {
        factory.configure(CborFactory.Feature.A, false);
        factory.configure(Parser.Feature.P, false);
        factory.configure(Generator.Feature.G, false);
        factory.configure(CborParser.Feature.C, false);
    }
}
