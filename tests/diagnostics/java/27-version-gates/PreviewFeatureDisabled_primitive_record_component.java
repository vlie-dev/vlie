//! verdict: javac 27.0.1.1 reject h=ebf78b93fb56a8c6 compiler.err.preview.feature.disabled.plural(compiler.misc.feature.primitive.patterns,-)@6:31
class PrimitiveRecordComponentPreviewOff {
    record R(int a) {}

    boolean f(Object o) {
        return o instanceof R(long y);
//~^ J27011 primitive-record-component-preview-off
    }
}
