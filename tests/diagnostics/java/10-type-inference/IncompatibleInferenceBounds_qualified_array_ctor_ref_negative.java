//! tests: J10002 qualified-array-constructor-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=164d67a30297bedc
// JLS 15.13: a qualified or enclosing-member array constructor reference
// (`a.b.Outer.Enum[]::new`, `a.b.Outer.Enum[][]::new`, `Inner[]::new`) keeps
// every qualifier segment and resolves in body scope instead of collapsing to
// `java.lang.Enum[]`.
// ===== file: a/b/Outer.java =====
package a.b;

public class Outer {
    public static final class Enum {
        public static final Enum TRUE = new Enum();
    }
}
// ===== file: Use.java =====
import java.util.List;
import java.util.stream.Stream;

class Use {
    static class Inner {}

    a.b.Outer.Enum[] qualified(List<a.b.Outer.Enum> list) {
        return list.toArray(a.b.Outer.Enum[]::new);
    }

    a.b.Outer.Enum[][] multiDim(Stream<a.b.Outer.Enum[]> stream) {
        return stream.toArray(a.b.Outer.Enum[][]::new);
    }

    Inner[] enclosingMember(List<Inner> list) {
        return list.toArray(Inner[]::new);
    }
}
