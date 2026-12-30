//! preview: true
//! xlint: preview
//! verdict: javac 27.0.1.1 accept h=ed9b0f81416819a4 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@8:35 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@13:42 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@19:24 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@19:42
class Components {
    record Point(int x, Object o, Integer n) {}

    boolean narrowed(Object o) {
        return o instanceof Point(byte b, Object a, Integer n);
//~^ J27022 primitive-record-component-pattern
    }

    boolean unboxed(Object o) {
        return o instanceof Point(int x, int a, Integer n);
//~^ J27022 primitive-record-component-pattern
    }

    String inSwitch(Object o) {
        return switch (o) {
            case Point(long l, Object a, int n) -> "long";
//~^ J27022 primitive-record-component-pattern
//~^^ J27022 primitive-record-component-pattern
            default -> "other";
        };
    }
}
