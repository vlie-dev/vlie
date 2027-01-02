//! preview: true
//! xlint: preview
//! tests: J27022 generic-component-primitive-conversion
//! tests: J27022 unnamed-captured-component-conversion
//! verdict: javac 27.0.1.1 accept h=d17396f59aa25966 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@10:43 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@14:43 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@18:39 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@22:43 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@26:39 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@30:56
record NumericBox<T extends Number>(T value) {}
record AnyBox<T>(T value) {}
class GenericRecordPreview {
    <T extends Integer> boolean widen(NumericBox<T> b) {
        return b instanceof NumericBox<T>(long n);
        //~^ J27022 generic-component-primitive-conversion
    }
    <T extends Number> boolean numeric(NumericBox<T> b) {
        return b instanceof NumericBox<T>(int n);
        //~^ J27022 generic-component-primitive-conversion
    }
    <T> boolean unconstrained(AnyBox<T> b) {
        return b instanceof AnyBox<T>(int n);
        //~^ J27022 generic-component-primitive-conversion
    }
    boolean captured(NumericBox<?> b) {
        return b instanceof NumericBox<?>(int n);
        //~^ J27022 generic-component-primitive-conversion
    }
    boolean unnamed(AnyBox<?> b) {
        return b instanceof AnyBox<?>(long _);
        //~^ J27022 unnamed-captured-component-conversion
    }
    boolean bounded(NumericBox<? extends Long> b) {
        return b instanceof NumericBox<? extends Long>(double _);
        //~^ J27022 unnamed-captured-component-conversion
    }
    boolean same(NumericBox<Integer> b) {
        return b instanceof NumericBox<Integer>(Integer _);
    }
}
