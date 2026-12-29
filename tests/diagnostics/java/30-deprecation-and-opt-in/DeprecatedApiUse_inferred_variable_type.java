//! release: 25
//! tests: J30002 inferred-variable-type
//! xlint: deprecation
//! verdict: javac 25.0.5 accept h=157f5672c7d796f0 compiler.warn.has.been.deprecated@40:38 compiler.warn.has.been.deprecated@43:14 compiler.warn.has.been.deprecated@45:31 compiler.warn.has.been.deprecated@47:33 compiler.warn.has.been.deprecated@49:33 compiler.warn.has.been.deprecated@51:14
// ===== file: lib/Codec.java =====
package lib;

@Deprecated
public interface Codec {
    String decode();
}
// ===== file: lib/Codecs.java =====
package lib;

import java.util.List;
import java.util.Optional;

@SuppressWarnings("deprecation")
public class Codecs {
    public static Optional<Codec> find() { return Optional.empty(); }

    public static List<Codec> all() { return null; }

    public static List<List<Codec>> nested() { return null; }

    public static List<Codec[]> arrays() { return null; }
}
// ===== file: Use.java =====
// A variable whose declaration names no type, a bare or `var` lambda
// parameter and an enhanced `for` variable written `var`, has the type javac
// infers, and each deprecated class that type names, its type arguments' and
// element types' included, is a use at the bare name or at `var`. A local
// `var` with an initializer is no such use, nor is one inside a deprecated
// method.
import java.util.function.BiConsumer;
import lib.Codecs;

class Use {
    void m() {
        Object a = Codecs.find().map(codec -> codec.decode());
//                                   ^ J30002 inferred-variable-type
        var all = Codecs.all();
        for (var c : Codecs.all()) { }
//           ^ J30002 inferred-variable-type
        Codecs.all().forEach((var c) -> { });
//                            ^ J30002 inferred-variable-type
        Codecs.nested().forEach(list -> { });
//                              ^ J30002 inferred-variable-type
        Codecs.arrays().forEach(array -> { });
//                              ^ J30002 inferred-variable-type
        for (var list : Codecs.nested()) { }
//           ^ J30002 inferred-variable-type
        BiConsumer<String, Object> plain = (x, y) -> { };
    }

    @Deprecated
    void old() {
        Object a = Codecs.find().map(codec -> codec.decode());
    }
}
